//! The output listener against a stand-in for the PLAP api and for storage, with real files.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    extract::{Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    routing::{post, put},
    Json, Router,
};
use backend::{
    application::ports::clients::container::HasUploadClient,
    infras::plap::worker_uploads::PlapWorkerUploads, trigger::output_listener::NewOutputListener,
};
use domain::{errors::DomainError, storage::StoragePrefix};
use dto::{
    resources::uploads::{PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse},
    response::{Failure, Response, DTO},
};
use pkg::{auth::claims::JWT, types::strings::URL};

const TOKEN: &str = "worker-token";
const STABLE: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Log {
    /// `(size, filename)` of every presign request
    presigned: Vec<(u64, String)>,
    /// `(path, body)` of every upload that was accepted
    stored: Vec<(String, Vec<u8>)>,
    /// signs urls without the public ACL
    forget_acl: bool,
    /// proofs the api would not take
    refused_proofs: usize,
}

struct Mock {
    addr: Mutex<Option<SocketAddr>>,
    log: Mutex<Log>,
}

fn body<D: DTO>(status: u16, reply: Response<D>) -> (StatusCode, String) {
    let status = StatusCode::from_u16(status).unwrap();
    (status, serde_json::to_string(&reply).unwrap())
}

fn failure<D: DTO>(error: DomainError) -> (StatusCode, String) {
    let reply = Response::<D>::No(Failure::new(error));
    body(403, reply)
}

async fn presign(
    State(mock): State<Arc<Mock>>,
    headers: HeaderMap,
    Json(payload): Json<PresignUploadPayload>,
) -> (StatusCode, String) {
    let mut log = mock.log.lock().unwrap();
    let sent = headers.get("authorization").and_then(|v| v.to_str().ok());
    if sent != Some(TOKEN) {
        return failure::<PresignUploadResponse>(DomainError::NotAllowed("worker".into()));
    }
    log.presigned
        .push((payload.size, payload.filename.to_string()));
    let addr = mock.addr.lock().unwrap().unwrap();
    // the slot is the api's to say, from the token
    let path = format!("worker/dash1/{}/{}", payload.prefix, payload.filename);
    let mut headers = std::collections::BTreeMap::new();
    if !log.forget_acl {
        headers.insert("x-amz-acl".to_string(), "public-read".to_string());
    }
    let reply = PresignUploadResponse {
        url: format!("http://{addr}/s3/{path}"),
        headers,
        public_url: format!("https://cdn.test/{path}"),
        path: domain::storage::StoragePath(path),
    };
    body(200, Response::Yes(reply))
}

/// the mac the api would find good
const GOOD_MAC: &str = "ab";

/// The api for a file made for `username`: it takes the proof if the mac is the good one (the
/// real check is the api's own, tested there), and then stores into that user's folder.
async fn presign_attributed(
    State(mock): State<Arc<Mock>>,
    headers: HeaderMap,
    Json(payload): Json<PresignAttributedPayload>,
) -> (StatusCode, String) {
    let mut log = mock.log.lock().unwrap();
    let sent = headers.get("authorization").and_then(|v| v.to_str().ok());
    if sent != Some(TOKEN) {
        return failure::<PresignUploadResponse>(DomainError::NotAllowed("worker".into()));
    }
    if payload.signature != GOOD_MAC.repeat(32) {
        log.refused_proofs += 1;
        return failure::<PresignUploadResponse>(DomainError::ValidationError(
            "the attribution is not valid".into(),
        ));
    }
    let addr = mock.addr.lock().unwrap().unwrap();
    let path = format!(
        "{}/{}/{}",
        payload.username, payload.prefix, payload.filename
    );
    let mut headers = std::collections::BTreeMap::new();
    headers.insert("x-amz-acl".to_string(), "public-read".to_string());
    let reply = PresignUploadResponse {
        url: format!("http://{addr}/s3/{path}"),
        headers,
        public_url: format!("https://cdn.test/{path}"),
        path: domain::storage::StoragePath(path),
    };
    body(200, Response::Yes(reply))
}

/// storage: refuses an upload without the signed ACL
async fn store(
    State(mock): State<Arc<Mock>>,
    UrlPath(path): UrlPath<String>,
    headers: HeaderMap,
    data: axum::body::Bytes,
) -> StatusCode {
    let acl = headers.get("x-amz-acl").and_then(|v| v.to_str().ok());
    let length = headers.get("content-length").and_then(|v| v.to_str().ok());
    assert_eq!(length, Some(data.len().to_string().as_str()));
    if acl != Some("public-read") {
        return StatusCode::FORBIDDEN;
    }
    mock.log.lock().unwrap().stored.push((path, data.to_vec()));
    StatusCode::OK
}

async fn start_mock() -> (Arc<Mock>, String) {
    let mock = Arc::new(Mock {
        addr: Mutex::new(None),
        log: Mutex::new(Log::default()),
    });
    let app = Router::new()
        .route("/hq/upload/presign/worker", post(presign))
        .route("/hq/upload/presign/attributed", post(presign_attributed))
        .route("/s3/{*path}", put(store))
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    *mock.addr.lock().unwrap() = Some(addr);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (mock, format!("http://{addr}"))
}

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const PNG_END: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];

/// a png as far as being complete goes: signature, anything, the closing chunk
fn png(body: &[u8]) -> Vec<u8> {
    [&PNG_SIGNATURE[..], body, &PNG_END[..]].concat()
}

fn webp(body: &[u8]) -> Vec<u8> {
    let size = (body.len() + 4) as u32;
    [b"RIFF", &size.to_le_bytes()[..], b"WEBP", body].concat()
}

fn mp4_box(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    [&((body.len() + 8) as u32).to_be_bytes()[..], name, body].concat()
}

fn watch_dir() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("worker-external-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// writes are spaced out, so that a changed modification time is certain
async fn pause() {
    tokio::time::sleep(Duration::from_millis(30)).await;
}

fn append(path: &Path, data: &[u8]) {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(data).unwrap();
}

fn stored(mock: &Mock) -> Vec<(String, Vec<u8>)> {
    mock.log.lock().unwrap().stored.clone()
}

struct Clients(PlapWorkerUploads);

impl HasUploadClient for Clients {
    type Upload = PlapWorkerUploads;
    fn upload_client(&self) -> &Self::Upload {
        &self.0
    }
}

fn clients(base: String) -> Clients {
    Clients(PlapWorkerUploads::new(
        reqwest::Client::new(),
        URL(base),
        JWT(TOKEN.into()),
    ))
}

fn listener<'a>(clients: &'a Clients, dir: &Path) -> NewOutputListener<'a, Clients> {
    NewOutputListener::new(
        clients,
        dir.to_path_buf(),
        StoragePrefix("outputs".into()),
        STABLE,
    )
}

#[tokio::test]
#[ignore = "uploader: the worker's own folder is todo!(), see todos/feats/workers-are-slots.md"]
async fn uploads_complete_files_as_public() {
    let (mock, base) = start_mock().await;
    let dir = watch_dir();
    std::fs::write(dir.join("old.png"), b"from before").unwrap();
    let clients = clients(base);
    let mut worker = listener(&clients, &dir);
    worker.start().await.unwrap();

    let t0 = Instant::now();
    let at = |secs: u64| t0 + Duration::from_secs(secs);
    let file = dir.join("new.png");

    // a file that is still being written is not uploaded, however long ago it appeared
    append(&file, &PNG_SIGNATURE);
    append(&file, b"part one, ");
    worker.tick(at(0)).await.unwrap();
    pause().await;
    append(&file, b"part two");
    append(&file, &PNG_END);
    worker.tick(at(5)).await.unwrap();
    assert!(stored(&mock).is_empty());
    // once it stays as it is
    worker.tick(at(7)).await.unwrap();
    assert_eq!(
        stored(&mock),
        vec![(
            "worker/dash1/outputs/new.png".to_string(),
            png(b"part one, part two")
        )]
    );
    // and only once. The file that was already there is never uploaded.
    worker.tick(at(20)).await.unwrap();
    assert_eq!(stored(&mock).len(), 1);

    // a file in a subfolder; one the api won't accept the name of
    std::fs::create_dir_all(dir.join("2026-12-03")).unwrap();
    std::fs::write(dir.join("2026-12-03/sub.webp"), webp(b"sub")).unwrap();
    std::fs::write(dir.join("bad(1).png"), png(b"bad")).unwrap();
    worker.tick(at(30)).await.unwrap();
    worker.tick(at(32)).await.unwrap();
    let names: Vec<_> = stored(&mock).into_iter().map(|(path, _)| path).collect();
    assert_eq!(
        names,
        vec![
            "worker/dash1/outputs/new.png",
            "worker/dash1/outputs/sub.webp"
        ]
    );
    assert!(mock
        .log
        .lock()
        .unwrap()
        .presigned
        .iter()
        .all(|(_, name)| name != "bad(1).png"));

    // an url that wouldn't make the file public is never used
    mock.log.lock().unwrap().forget_acl = true;
    std::fs::write(dir.join("private.png"), png(b"private")).unwrap();
    worker.tick(at(50)).await.unwrap();
    worker.tick(at(52)).await.unwrap();
    worker.tick(at(80)).await.unwrap();
    assert_eq!(stored(&mock).len(), 2);

    std::fs::remove_dir_all(&dir).unwrap();
}

/// the writer is stalled for far longer than the settle time, with the file half written
#[tokio::test]
#[ignore = "uploader: the worker's own folder is todo!(), see todos/feats/workers-are-slots.md"]
async fn a_stalled_mp4_waits_for_its_index() {
    let (mock, base) = start_mock().await;
    let dir = watch_dir();
    let clients = clients(base);
    let mut worker = listener(&clients, &dir);
    worker.start().await.unwrap();

    let t0 = Instant::now();
    let at = |secs: u64| t0 + Duration::from_secs(secs);
    let file = dir.join("clip.mp4");
    // ffmpeg's open ended `mdat`: its size isn't known until the end
    append(&file, &mp4_box(b"ftyp", b"isom0000"));
    append(&file, &[0, 0, 0, 0]);
    append(&file, b"mdat");
    append(&file, &[9; 64]);
    worker.tick(at(0)).await.unwrap();
    // an hour of nothing happening to it
    worker.tick(at(10)).await.unwrap();
    worker.tick(at(3_600)).await.unwrap();
    assert!(stored(&mock).is_empty());
    assert!(mock.log.lock().unwrap().presigned.is_empty());

    // the writer is back: it fixes the size of `mdat` and adds the index
    pause().await;
    let mut finished = mp4_box(b"ftyp", b"isom0000");
    finished.extend(mp4_box(b"mdat", &[9; 64]));
    finished.extend(mp4_box(b"moov", b"index"));
    std::fs::write(&file, &finished).unwrap();
    worker.tick(at(3_700)).await.unwrap();
    assert!(stored(&mock).is_empty());
    worker.tick(at(3_702)).await.unwrap();
    assert_eq!(
        stored(&mock),
        vec![("worker/dash1/outputs/clip.mp4".to_string(), finished)]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// a finished mp4, as ffmpeg leaves one
fn finished_mp4(frames: u8) -> Vec<u8> {
    let mut mp4 = mp4_box(b"ftyp", b"isom0000");
    mp4.extend(mp4_box(b"mdat", &[frames; 64]));
    mp4.extend(mp4_box(b"moov", b"index"));
    mp4
}

/// The api names the video it asks ComfyUI for after a proof; the worker hands the proof back.
#[tokio::test]
#[ignore = "uploader: the worker's own folder is todo!(), see todos/feats/workers-are-slots.md"]
async fn a_file_named_after_a_proof_goes_to_its_users_folder() {
    let (mock, base) = start_mock().await;
    let dir = watch_dir();
    let clients = clients(base);
    let mut worker = listener(&clients, &dir);
    worker.start().await.unwrap();

    let good = GOOD_MAC.repeat(32);
    let bad = "cd".repeat(32);
    let files = [
        // a user, and one whose name holds the characters the proof is cut at
        (
            format!("alice-1796262345-{good}_00001_.mp4"),
            "alice/outputs/",
        ),
        (
            format!("dash-worker-1-{good}_00002_.mp4"),
            "dash-worker/outputs/",
        ),
        // the api doesn't take this proof: the worker's own folder, the file's own name
        (
            format!("bob-1796262345-{bad}_00003_.mp4"),
            "worker/dash1/outputs/",
        ),
        // no proof at all
        ("clip.mp4".to_string(), "worker/dash1/outputs/"),
    ];
    std::fs::create_dir_all(dir.join("video")).unwrap();
    for (name, _) in &files {
        std::fs::write(dir.join("video").join(name), finished_mp4(3)).unwrap();
    }
    let t0 = Instant::now();
    worker.tick(t0).await.unwrap();
    worker.tick(t0 + Duration::from_secs(2)).await.unwrap();

    let stored = stored(&mock);
    assert_eq!(stored.len(), 4, "{stored:?}");
    for (name, folder) in &files {
        let wanted = format!("{folder}{name}");
        assert!(
            stored
                .iter()
                .any(|(path, bytes)| *path == wanted && *bytes == finished_mp4(3)),
            "{wanted} is not in {stored:?}"
        );
    }
    assert_eq!(mock.log.lock().unwrap().refused_proofs, 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_good_proof_is_uploaded_with_the_workers_token() {
    let (mock, base) = start_mock().await;
    let dir = watch_dir();
    let clients = clients(base);
    let mut worker = listener(&clients, &dir);
    worker.start().await.unwrap();

    let name = format!("alice-1796262345-{}_00001_.mp4", GOOD_MAC.repeat(32));
    std::fs::write(dir.join(&name), finished_mp4(3)).unwrap();
    let t0 = Instant::now();
    worker.tick(t0).await.unwrap();
    worker.tick(t0 + Duration::from_secs(2)).await.unwrap();

    assert_eq!(
        stored(&mock),
        vec![(format!("alice/outputs/{name}"), finished_mp4(3))]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

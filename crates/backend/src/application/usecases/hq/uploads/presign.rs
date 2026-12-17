use std::time::Duration;

use domain::{
    ctx::Context,
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
    storyboard::inference::Medium,
};
use dto::resources::uploads::{PresignUploadPayload, PresignUploadResponse};
use pkg::{
    auth::claims::Username,
    macros::trait_clients,
    types::{strings::Filename, time::TimestampMS},
};

use crate::application::ports::{
    clients::{container::HasOutputStorage, storage::StorageClient},
    usecase::UsecaseAPI,
};

const MAX_UPLOAD_SIZE: u64 = 20 * 1024 * 1024;
/// longest extension kept from the client's file name
const MAX_EXTENSION: usize = 8;
/// the prefix of what a user uploads to make an output from, which is not one itself
const INPUT_PREFIX: &str = "input";
/// only has to cover the start of the upload, not its whole duration
const URL_TTL: Duration = Duration::from_secs(5 * 60);

trait_clients!(PresignClients, HasOutputStorage);

pub struct PresignUploadSvc<'a, C: PresignClients> {
    clients: &'a C,
    ctx: &'a Context,
    payload: PresignUploadPayload,
    now: TimestampMS,
}

impl<'a, C: PresignClients> PresignUploadSvc<'a, C> {
    pub fn new(
        clients: &'a C,
        ctx: &'a Context,
        payload: PresignUploadPayload,
        now: TimestampMS,
    ) -> Self {
        Self {
            clients,
            ctx,
            payload,
            now,
        }
    }
}

fn assert_size(size: u64) -> Result<(), DomainError> {
    if size == 0 {
        return Err(DomainError::ValidationError(
            "size must be greater than zero".into(),
        ));
    }
    if size > MAX_UPLOAD_SIZE {
        return Err(DomainError::TransferTooLarge {
            size,
            limit: MAX_UPLOAD_SIZE,
        });
    }
    Ok(())
}

/// `<username>/<date>/<folder>/<timestamp ms>-<random>.<extension>`
///
/// The folder is the client's prefix, except for an image or a video (going by the extension):
/// those are stored in `image/` or `video/`, whoever sends them, so that each kind can be listed
/// alone. Inputs are not outputs, and stay where the client puts them.
///
/// The name is the server's: the client's file name only lends its extension, so a
/// client can neither overwrite an earlier upload nor guess another's path. The
/// timestamp leads, so listing a folder gives the uploads in the order they came.
fn store_path(
    username: &Username,
    now: TimestampMS,
    prefix: &StoragePrefix,
    filename: &Filename,
    id: uuid::Uuid,
) -> StoragePath {
    let date_string = now.to_datestring().unwrap_or("UNKNOWN-DATE".into());
    let name = random_name(filename, now, id);
    let folder = match Medium::of_file(&name.0) {
        Some(medium) if prefix.0 != INPUT_PREFIX => StoragePrefix(medium.folder().into()),
        _ => prefix.clone(),
    };
    StoragePath(format!("{username}/{date_string}/{}", folder.file(&name)))
}

/// A presigned upload into the folder of `username`: what `PresignUploadSvc` gives the user
/// of the request, and the attributed presign gives the user a file was made for.
pub(super) async fn presign_for<C: PresignClients>(
    clients: &C,
    username: &Username,
    now: TimestampMS,
    payload: &PresignUploadPayload,
) -> Result<PresignUploadResponse, DomainError> {
    assert_size(payload.size)?;
    let path = store_path(
        username,
        now,
        &payload.prefix,
        &payload.filename,
        uuid::Uuid::new_v4(),
    );
    let storage = clients.output_storage();
    let put = storage.presigned_put(&path, payload.size, URL_TTL).await?;
    let public_url = storage.public_url(&path);
    Ok(PresignUploadResponse {
        url: put.url,
        headers: put.headers.into_iter().collect(),
        public_url,
        path,
    })
}

/// `<timestamp ms>-<id>.<extension of the client's name>`; no extension if it has none, or
/// a strange one. The timestamp is zero padded, so names sort by time as plain text.
fn random_name(client_name: &Filename, now: TimestampMS, id: uuid::Uuid) -> Filename {
    let extension = client_name
        .0
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|ext| {
            (1..=MAX_EXTENSION).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
        });
    let stem = format!("{:013}-{id}", now.0);
    let name = match extension {
        Some(ext) => format!("{stem}.{ext}"),
        None => stem,
    };
    Filename::try_from(name).expect("a uuid and an alphanumeric extension are a valid filename")
}

impl<C: PresignClients> UsecaseAPI<PresignUploadResponse> for PresignUploadSvc<'_, C> {
    async fn exec(&self) -> Result<PresignUploadResponse, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        presign_for(self.clients, &auth.username, self.now, &self.payload).await
    }
}

#[cfg(test)]
mod tests {
    use domain::storage::StoragePrefix;
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::time::Timestamp,
    };

    use crate::application::ports::clients::storage::{MockStorageClient, PresignedPut};

    use super::*;

    /// 2026-11-30T00:00:00Z
    const NOW: TimestampMS = TimestampMS(1_795_996_800_000);

    struct Clients(MockStorageClient);

    impl HasOutputStorage for Clients {
        type OutputStorage = MockStorageClient;
        fn output_storage(&self) -> &Self::OutputStorage {
            &self.0
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn authorized() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    async fn exec(
        clients: &Clients,
        ctx: &Context,
        size: u64,
    ) -> Result<PresignUploadResponse, DomainError> {
        let payload = PresignUploadPayload {
            size,
            prefix: StoragePrefix("input".into()),
            filename: "photo.jpg".to_string().try_into().expect("valid filename"),
        };
        PresignUploadSvc::new(clients, ctx, payload, NOW)
            .exec()
            .await
    }

    #[tokio::test]
    async fn size_at_the_limit_is_signed() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage
            .expect_presigned_put()
            .withf(|path, size, _| is_random_jpg(&path.0) && *size == MAX_UPLOAD_SIZE)
            .once()
            .returning(|_, _, _| {
                Ok(PresignedPut {
                    url: "signed".into(),
                    headers: vec![("x-amz-acl".into(), "public-read".into())],
                })
            });
        storage
            .expect_public_url()
            .returning(|path| format!("https://cdn/{path}"));

        let response = exec(&Clients(storage), &authorized(), MAX_UPLOAD_SIZE).await?;
        assert_eq!(response.url, "signed");
        assert_eq!(response.headers["x-amz-acl"], "public-read");
        assert!(is_random_jpg(&response.path.0), "{}", response.path);
        assert_eq!(
            response.public_url,
            format!("https://cdn/{}", response.path)
        );
        Ok(())
    }

    /// `alice/2026-11-30/input/<NOW ms>-<uuid>.jpg`, whatever the uuid
    fn is_random_jpg(path: &str) -> bool {
        let name = path.strip_prefix("alice/2026-11-30/input/");
        name.and_then(|n| n.strip_suffix(".jpg"))
            .and_then(|n| n.strip_prefix(&format!("{:013}-", NOW.0)))
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
    }

    #[test]
    fn name_keeps_only_a_sane_extension() {
        let id = uuid::Uuid::nil();
        let name = |s: &str| random_name(&s.to_string().try_into().unwrap(), TimestampMS(42), id).0;
        let nil = format!("0000000000042-{id}");
        assert_eq!(name("My Photo.PNG"), format!("{nil}.png"));
        assert_eq!(name("a.tar.gz"), format!("{nil}.gz"));
        assert_eq!(name("noext"), nil);
        assert_eq!(name("trailing."), nil);
        assert_eq!(name("a.waytoolongextension"), nil);
        assert_eq!(name("a. x"), nil);
    }

    #[test]
    fn names_sort_by_time() {
        let file: Filename = "a.png".to_string().try_into().unwrap();
        let at = |ms| random_name(&file, TimestampMS(ms), uuid::Uuid::new_v4()).0;
        // a later upload sorts after, even across a digit count change and a lower uuid
        assert!(at(999) < at(1_000));
        assert!(at(1_795_996_800_000) < at(1_795_996_800_001));
    }

    #[test]
    fn images_and_videos_are_stored_apart_and_inputs_are_not() {
        let alice = Username("alice".into());
        let path = |prefix: &str, file: &str| {
            let (prefix, file) = (StoragePrefix(prefix.into()), file.to_string());
            store_path(
                &alice,
                NOW,
                &prefix,
                &file.try_into().unwrap(),
                uuid::Uuid::nil(),
            )
            .0
        };
        let day = "alice/2026-11-30";
        let name = format!("{:013}-{}", NOW.0, uuid::Uuid::nil());
        // whatever prefix the worker has
        for prefix in ["outputs", "video", "whatever"] {
            assert_eq!(path(prefix, "a.mp4"), format!("{day}/video/{name}.mp4"));
            assert_eq!(path(prefix, "a.WEBM"), format!("{day}/video/{name}.webm"));
            assert_eq!(path(prefix, "a.png"), format!("{day}/image/{name}.png"));
            assert_eq!(path(prefix, "a.jpeg"), format!("{day}/image/{name}.jpeg"));
            // neither: the client's folder
            assert_eq!(path(prefix, "a.txt"), format!("{day}/{prefix}/{name}.txt"));
        }
        // an image someone uploads to make a video from
        assert_eq!(path("input", "a.png"), format!("{day}/input/{name}.png"));
    }

    #[tokio::test]
    async fn two_uploads_of_the_same_file_get_different_paths() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage
            .expect_presigned_put()
            .times(2)
            .returning(|_, _, _| {
                Ok(PresignedPut {
                    url: "signed".into(),
                    headers: vec![],
                })
            });
        storage.expect_public_url().returning(|path| path.0.clone());
        let clients = Clients(storage);
        let first = exec(&clients, &authorized(), 1).await?;
        let second = exec(&clients, &authorized(), 1).await?;
        assert_ne!(first.path.0, second.path.0);
        Ok(())
    }

    #[tokio::test]
    async fn size_above_the_limit_is_rejected() {
        // a mock without expectations panics if anything gets signed
        let clients = Clients(MockStorageClient::new());
        let result = exec(&clients, &authorized(), MAX_UPLOAD_SIZE + 1).await;
        assert!(matches!(result, Err(DomainError::TransferTooLarge { .. })));
    }

    #[tokio::test]
    async fn empty_file_is_rejected() {
        let clients = Clients(MockStorageClient::new());
        let result = exec(&clients, &authorized(), 0).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn guest_is_rejected() {
        let clients = Clients(MockStorageClient::new());
        let result = exec(&clients, &Context::guest(trace_id()), 1).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

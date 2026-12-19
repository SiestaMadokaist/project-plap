//! plap-ec2, the control plane of the GPU instances, as the api sees it.
//!
//! The api is a user of its own, with the role `api`, and proves it on every request by signing it
//! with its wallet (`API_PRIVKEY`). There is no login and no token. What is signed, and how, is
//! decided by `nodes/ec2/src/signed.ts`, which checks it: `signed_message` here has to say the
//! same, and a test holds it to a signature that code made.

use std::net::{IpAddr, Ipv4Addr};

use domain::{
    commands::compute::{ComputeInstance, ComputeInstanceID, SpawnRequest},
    errors::DomainError,
};
use pkg::types::{
    crypto::{Eth0x, EthPriv},
    strings::URL,
    time::Timestamp,
};
use reqwest::StatusCode;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::{
    application::ports::clients::compute::ComputeClient,
    infras::authorizer::ecdsa::{eip191, PrivKey},
};

/// The text a request is signed as: the route, the time and the body are in it, so a signature
/// fits one call only, and goes stale. `body` is the exact bytes that are sent.
pub fn signed_message(method: &str, path: &str, timestamp: Timestamp, body: &[u8]) -> String {
    let digest = hex::encode(Sha256::digest(body));
    format!("plap-ec2 v1\n{method} {path}\n{}\n{digest}", timestamp.0)
}

struct Enabled {
    client: reqwest::Client,
    /// an origin: the route is what is signed, so there is no path to put before it
    base: URL,
    key: PrivKey,
}

pub struct PlapEc2 {
    inner: Option<Enabled>,
}

/// whether it is configured, and nothing of the key
impl std::fmt::Debug for PlapEc2 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlapEc2")
            .field("enabled", &self.inner.is_some())
            .finish()
    }
}

fn unreachable(e: reqwest::Error) -> DomainError {
    DomainError::HttpConnectionFailed(e.without_url().to_string())
}

fn snippet(text: &str) -> String {
    text.chars().take(200).collect()
}

/// What the control plane said when it refused: `{"error": "..."}`.
fn refusal(status: StatusCode, text: &str) -> DomainError {
    let message = serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| snippet(text));
    match status {
        StatusCode::BAD_REQUEST => DomainError::ValidationError(message),
        StatusCode::UNAUTHORIZED => {
            DomainError::NotAllowed("plap-ec2 does not accept the signature of this api".into())
        }
        StatusCode::FORBIDDEN => DomainError::NotAllowed(
            "plap-ec2 does not know this api as a user with the role api".into(),
        ),
        other => DomainError::ApiError(format!("plap-ec2 answered {other}: {message}")),
    }
}

/// `{ "instance": { ... } }`, and the same inside `instances`
#[derive(Deserialize)]
struct InstanceOut {
    instance: Wire,
}

#[derive(Deserialize)]
struct ListOut {
    instances: Vec<Wire>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wire {
    id: String,
    state: String,
    #[serde(rename = "type")]
    tipe: Option<String>,
    public_ip: Option<IpAddr>,
    spot: bool,
    /// the worker it was launched for: the tag set at spawn
    owner: Option<String>,
}

impl From<Wire> for ComputeInstance {
    fn from(w: Wire) -> Self {
        ComputeInstance {
            ip: w.public_ip,
            id: ComputeInstanceID(w.id),
            is_spot: w.spot,
            status: w.state,
            tipe: w.tipe.unwrap_or_else(|| "unknown".into()),
            owner: w.owner,
        }
    }
}

/// answers whose content isn't needed
#[derive(Deserialize)]
struct Ignored {}

#[derive(Deserialize)]
struct Cleared {
    released: bool,
}

/// `/compute/spawn`'s body: the names of EC2's `RunInstances` input, for what it takes.
fn spawn_body(request: &SpawnRequest) -> Value {
    let mut input = serde_json::Map::new();
    if let Some(image) = &request.image_id {
        input.insert("ImageId".into(), json!(image));
    }
    if let Some(tipe) = &request.instance_type {
        input.insert("InstanceType".into(), json!(tipe));
    }
    if let Some(template) = &request.launch_template {
        let mut t = serde_json::Map::new();
        t.insert("LaunchTemplateId".into(), json!(template.id));
        if let Some(version) = &template.version {
            t.insert("Version".into(), json!(version));
        }
        input.insert("LaunchTemplate".into(), Value::Object(t));
    }
    if request.spot {
        input.insert(
            "InstanceMarketOptions".into(),
            json!({"MarketType": "spot"}),
        );
    }
    let mut body = json!({ "input": input });
    if let Some(ip) = request.ip {
        body["ip"] = json!(ip.to_string());
    }
    body
}

impl PlapEc2 {
    /// Not configured: every call is a `Prerequisite` error. For a deployment that has no
    /// control plane (a local run).
    pub fn disabled() -> Self {
        Self { inner: None }
    }

    /// `base` is the origin plap-ec2 is at (no path). `address` is the address the api is a user
    /// as, and it has to be the one `wallet` makes, or every request would be refused as coming
    /// from somebody else.
    pub fn new(
        client: reqwest::Client,
        base: &URL,
        wallet: &EthPriv,
        address: &Eth0x,
    ) -> Result<Self, DomainError> {
        let invalid = |e: String| DomainError::ValidationError(e);
        let parsed = reqwest::Url::parse(&base.0).map_err(|e| invalid(format!("EC2_URL: {e}")))?;
        if parsed.path() != "/" || parsed.query().is_some() {
            return Err(invalid("EC2_URL must be an origin, with no path".into()));
        }
        let key = PrivKey::new(wallet).map_err(|e| invalid(format!("API_PRIVKEY: {e}")))?;
        let derived = key
            .pubkey()
            .address()
            .map_err(|e| invalid(format!("API_PRIVKEY: {e}")))?;
        if derived.get().s.to_lowercase() != address.get().s.to_lowercase() {
            return Err(invalid(
                "API_ADDRESS is not the address of API_PRIVKEY".into(),
            ));
        }
        Ok(Self {
            inner: Some(Enabled {
                client,
                base: URL(base.0.trim_end_matches('/').to_string()),
                key,
            }),
        })
    }

    /// One signed call. `body` is serialized once, and those bytes are what is signed and sent.
    async fn call<T: DeserializeOwned>(
        &self,
        path: &str,
        body: Option<Value>,
    ) -> Result<T, DomainError> {
        let Some(enabled) = &self.inner else {
            return Err(DomainError::Prerequisite(
                "plap-ec2 is not configured".into(),
            ));
        };
        let bytes = match &body {
            Some(value) => {
                serde_json::to_vec(value).map_err(|e| DomainError::Serialize(e.to_string()))?
            }
            None => Vec::new(),
        };
        let now = Timestamp::now();
        let signature = enabled
            .key
            .sign(&eip191(&signed_message("POST", path, now, &bytes)));
        let response = enabled
            .client
            .post(enabled.base.e(path).0)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header("x-timestamp", now.0.to_string())
            .header("x-signature", signature.to_string())
            .body(bytes)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        let text = response.text().await.map_err(unreachable)?;
        if !status.is_success() {
            return Err(refusal(status, &text));
        }
        serde_json::from_str(&text).map_err(|_| {
            DomainError::ApiError(format!(
                "plap-ec2 gave an unexpected answer: {}",
                snippet(&text)
            ))
        })
    }

    async fn instance(
        &self,
        path: &str,
        body: Option<Value>,
    ) -> Result<ComputeInstance, DomainError> {
        let out: InstanceOut = self.call(path, body).await?;
        Ok(out.instance.into())
    }
}

impl ComputeClient for PlapEc2 {
    async fn list_all(&self) -> Result<Vec<ComputeInstance>, DomainError> {
        todo!("ec2: POST /compute/list-all, signed like the others; plap-ec2 describes the region without the managed-tag filter (nodes/ec2: a route to add) and keeps what is not terminated")
    }

    async fn list(&self) -> Result<Vec<ComputeInstance>, DomainError> {
        let out: ListOut = self.call("/compute/list", None).await?;
        Ok(out.instances.into_iter().map(Into::into).collect())
    }

    async fn status(&self, id: &ComputeInstanceID) -> Result<ComputeInstance, DomainError> {
        self.instance("/compute/status", Some(json!({ "instance_id": id.0 })))
            .await
    }

    async fn spawn(&self, request: &SpawnRequest) -> Result<ComputeInstance, DomainError> {
        self.instance("/compute/spawn", Some(spawn_body(request)))
            .await
    }

    async fn start(
        &self,
        id: &ComputeInstanceID,
        ip: Option<IpAddr>,
    ) -> Result<ComputeInstance, DomainError> {
        let mut body = json!({ "instance_id": id.0 });
        if let Some(ip) = ip {
            body["ip"] = json!(ip.to_string());
        }
        self.instance("/compute/start", Some(body)).await
    }

    async fn stop(&self, id: &ComputeInstanceID) -> Result<ComputeInstance, DomainError> {
        self.instance("/compute/stop", Some(json!({ "instance_id": id.0 })))
            .await
    }

    async fn reboot(&self, id: &ComputeInstanceID) -> Result<ComputeInstance, DomainError> {
        self.instance("/compute/reboot", Some(json!({ "instance_id": id.0 })))
            .await
    }

    async fn terminate(&self, id: &ComputeInstanceID) -> Result<ComputeInstance, DomainError> {
        self.instance("/compute/terminate", Some(json!({ "instance_id": id.0 })))
            .await
    }

    async fn whitelist(&self, ip: IpAddr) -> Result<(), DomainError> {
        let _: Ignored = self
            .call("/compute/whitelist", Some(json!({ "ip": ip.to_string() })))
            .await?;
        Ok(())
    }

    async fn dns_set(&self, ip: Ipv4Addr) -> Result<(), DomainError> {
        let _: Ignored = self
            .call("/compute/dns/set", Some(json!({ "ip": ip.to_string() })))
            .await?;
        Ok(())
    }

    async fn dns_clear(&self, ip: Ipv4Addr) -> Result<bool, DomainError> {
        let out: Cleared = self
            .call("/compute/dns/clear", Some(json!({ "ip": ip.to_string() })))
            .await?;
        Ok(out.released)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{
        body::Bytes,
        extract::State,
        http::{HeaderMap, StatusCode, Uri},
        Router,
    };
    use domain::commands::compute::LaunchTemplate;
    use pkg::types::crypto::EthSign;

    use super::*;
    use crate::infras::authorizer::ecdsa::recover;

    /// Hardhat's well-known dev account 0: public, never holds funds.
    const PRIVKEY: &str = "ac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
    const ADDRESS: &str = "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266";

    /// What nodes/ec2 (`signedMessage`, ethers' `signMessage`) made for this request: the text,
    /// and the signature of it. The same key signs the same text to the same bytes (ECDSA with a
    /// deterministic nonce), so the two sides can be held to each other.
    const START_BODY: &str = r#"{"instance_id":"i-0123456789abcdef0"}"#;
    const START_MESSAGE: &str = "plap-ec2 v1\nPOST /compute/start\n1797034352\n0f4f1f09f17cc352e712f192f260831ebb094ebae78136fa879277b9b8475d7d";
    const START_SIGNATURE: &str = "0x3212dfa5030fa5fd57dab5690104d67b62ad0051a82fc6df5cf47078cda08f6b5f65a8271087676e438bcf6fe430a9eccd54730955851e27628afe033eca32a91c";
    const LIST_MESSAGE: &str = "plap-ec2 v1\nPOST /compute/list\n1797034352\ne3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const LIST_SIGNATURE: &str = "0xbcbb285ae8cbb79c49dfc8ff7dc2b364f4e7cc3e96fd50c49ab2770162a5e7f22d13ff46f791e150c8dd91525a63ab324be9dd8e16caa548056311af45eaf6ad1c";

    fn key() -> PrivKey {
        PrivKey::new(&EthPriv::try_from(PRIVKEY).unwrap()).unwrap()
    }

    fn id(s: &str) -> ComputeInstanceID {
        ComputeInstanceID(s.into())
    }

    #[test]
    fn the_text_and_the_signature_are_the_ones_the_service_checks() {
        let at = Timestamp(1_797_034_352);
        let message = signed_message("POST", "/compute/start", at, START_BODY.as_bytes());
        assert_eq!(message, START_MESSAGE);
        assert_eq!(key().sign(&eip191(&message)).to_string(), START_SIGNATURE);
        // no body signs the digest of nothing
        let message = signed_message("POST", "/compute/list", at, b"");
        assert_eq!(message, LIST_MESSAGE);
        assert_eq!(key().sign(&eip191(&message)).to_string(), LIST_SIGNATURE);
    }

    #[test]
    fn spawn_asks_in_the_names_of_run_instances_and_only_for_what_is_given() {
        let request = SpawnRequest {
            image_id: Some("ami-0123456789abcdef0".into()),
            instance_type: Some("g6.xlarge".into()),
            launch_template: Some(LaunchTemplate {
                id: "lt-0123456789abcdef0".into(),
                version: Some("$Latest".into()),
            }),
            spot: true,
            ip: Some("203.0.113.7".parse().unwrap()),
        };
        assert_eq!(
            spawn_body(&request),
            json!({
                "input": {
                    "ImageId": "ami-0123456789abcdef0",
                    "InstanceType": "g6.xlarge",
                    "LaunchTemplate": {"LaunchTemplateId": "lt-0123456789abcdef0", "Version": "$Latest"},
                    "InstanceMarketOptions": {"MarketType": "spot"},
                },
                "ip": "203.0.113.7",
            })
        );
        let bare = SpawnRequest {
            image_id: None,
            instance_type: None,
            launch_template: Some(LaunchTemplate {
                id: "lt-0123456789abcdef0".into(),
                version: None,
            }),
            spot: false,
            ip: None,
        };
        assert_eq!(
            spawn_body(&bare),
            json!({"input": {"LaunchTemplate": {"LaunchTemplateId": "lt-0123456789abcdef0"}}})
        );
    }

    #[test]
    fn a_wrong_setup_is_refused_when_it_is_made_not_at_the_first_call() {
        let client = reqwest::Client::new();
        let wallet = EthPriv::try_from(PRIVKEY).unwrap();
        let address = Eth0x::eth(ADDRESS).unwrap();
        let ok = |url: &str| PlapEc2::new(client.clone(), &URL(url.into()), &wallet, &address);
        assert!(ok("https://plap-ec2.example").is_ok());
        assert!(ok("https://plap-ec2.example/").is_ok());
        // the route is what is signed: a path in front of it would never match
        for bad in [
            "https://plap-ec2.example/v1",
            "https://plap-ec2.example/?a=b",
            "plap-ec2",
            "",
        ] {
            assert!(
                matches!(ok(bad), Err(DomainError::ValidationError(_))),
                "{bad}"
            );
        }
        // an address that isn't the key's
        let other = Eth0x::eth("0x70997970c51812dc3a010c7d01b50e0d17dc79c8").unwrap();
        let result = PlapEc2::new(
            client,
            &URL("https://plap-ec2.example".into()),
            &wallet,
            &other,
        );
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn without_a_setup_every_call_is_a_prerequisite_error() {
        let plane = PlapEc2::disabled();
        assert!(matches!(
            plane.list().await,
            Err(DomainError::Prerequisite(_))
        ));
        assert!(matches!(
            plane.stop(&id("i-1")).await,
            Err(DomainError::Prerequisite(_))
        ));
        assert_eq!(format!("{plane:?}"), "PlapEc2 { enabled: false }");
    }

    /// what a request looked like to the server
    #[derive(Debug, Clone)]
    struct Seen {
        path: String,
        timestamp: String,
        signature: String,
        body: Vec<u8>,
    }

    type Log = Arc<Mutex<Vec<Seen>>>;

    /// a plap-ec2 that records what it was sent and answers `status` with `answer`
    async fn serve(status: u16, answer: &'static str) -> (PlapEc2, Log) {
        async fn record(
            State((log, status, answer)): State<(Log, u16, &'static str)>,
            uri: Uri,
            headers: HeaderMap,
            body: Bytes,
        ) -> (StatusCode, String) {
            let header = |name: &str| {
                headers
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_string()
            };
            log.lock().unwrap().push(Seen {
                path: uri.path().into(),
                timestamp: header("x-timestamp"),
                signature: header("x-signature"),
                body: body.to_vec(),
            });
            (StatusCode::from_u16(status).unwrap(), answer.to_string())
        }
        let log: Log = Arc::default();
        let app = Router::new()
            .fallback(record)
            .with_state((log.clone(), status, answer));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = URL(format!("http://{}", listener.local_addr().unwrap()));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let plane = PlapEc2::new(
            reqwest::Client::new(),
            &url,
            &EthPriv::try_from(PRIVKEY).unwrap(),
            &Eth0x::eth(ADDRESS).unwrap(),
        )
        .unwrap();
        (plane, log)
    }

    const INSTANCE: &str = r#"{"instance":{"id":"i-0123456789abcdef0","state":"running","type":"g6.xlarge","publicIp":"198.51.100.9","privateIp":"10.0.0.1","name":"gpu","spot":true,"launchedAt":"2026-12-12T00:00:00.000Z"}}"#;

    #[tokio::test]
    async fn every_call_is_signed_over_its_route_time_and_exact_body_by_the_api() {
        let (plane, log) = serve(200, INSTANCE).await;
        let before = Timestamp::now().0;
        plane
            .start(
                &id("i-0123456789abcdef0"),
                Some("203.0.113.7".parse().unwrap()),
            )
            .await
            .unwrap();
        let seen = log.lock().unwrap()[0].clone();
        assert_eq!(seen.path, "/compute/start");
        assert_eq!(
            serde_json::from_slice::<Value>(&seen.body).unwrap(),
            json!({"instance_id": "i-0123456789abcdef0", "ip": "203.0.113.7"})
        );
        // the time is now, in whole seconds, and what the server hashes is what it received
        let at = Timestamp(seen.timestamp.parse().unwrap());
        assert!((before..=before + 5).contains(&at.0), "{at:?}");
        let message = signed_message("POST", &seen.path, at, &seen.body);
        // the signature recovers to the api's own address: what plap-ec2 does to know who called
        let signature = EthSign::try_from(seen.signature.as_str()).unwrap();
        let signer = recover(&eip191(&message), &signature)
            .unwrap()
            .address()
            .unwrap();
        assert_eq!(signer.get().s, ADDRESS);
    }

    #[tokio::test]
    async fn a_call_without_a_body_sends_none_and_signs_the_empty_digest() {
        let (plane, log) = serve(200, r#"{"instances":[]}"#).await;
        assert!(plane.list().await.unwrap().is_empty());
        let seen = log.lock().unwrap()[0].clone();
        assert_eq!((seen.path.as_str(), seen.body.len()), ("/compute/list", 0));
        let message = signed_message(
            "POST",
            "/compute/list",
            Timestamp(seen.timestamp.parse().unwrap()),
            b"",
        );
        let signature = EthSign::try_from(seen.signature.as_str()).unwrap();
        let signer = recover(&eip191(&message), &signature)
            .unwrap()
            .address()
            .unwrap();
        assert_eq!(signer.get().s, ADDRESS);
    }

    #[tokio::test]
    async fn an_instance_is_read_into_the_one_the_frontend_already_knows() {
        let (plane, _) = serve(200, INSTANCE).await;
        let got = plane.status(&id("i-0123456789abcdef0")).await.unwrap();
        assert_eq!(got.id, id("i-0123456789abcdef0"));
        assert_eq!(got.status, "running");
        assert_eq!(got.tipe, "g6.xlarge");
        assert!(got.is_spot);
        assert_eq!(got.ip, Some("198.51.100.9".parse().unwrap()));
        // one that has no address yet, and no type
        let (plane, _) = serve(200, r#"{"instance":{"id":"i-1","state":"pending","type":null,"publicIp":null,"spot":false}}"#).await;
        let got = plane.status(&id("i-1")).await.unwrap();
        assert_eq!(
            (got.ip, got.tipe.as_str(), got.is_spot),
            (None, "unknown", false)
        );
        let (plane, _) = serve(200, r#"{"instances":[{"id":"i-1","state":"stopped","type":"g5.xlarge","publicIp":null,"spot":false},{"id":"i-2","state":"running","type":"g6.xlarge","publicIp":"198.51.100.9","spot":true}]}"#).await;
        let all = plane.list().await.unwrap();
        assert_eq!(
            all.iter().map(|i| i.id.0.as_str()).collect::<Vec<_>>(),
            ["i-1", "i-2"]
        );
    }

    #[tokio::test]
    async fn the_other_calls_go_to_their_routes_with_their_bodies() {
        let (plane, log) = serve(
            200,
            r#"{"name":"plap-engine.example","released":true,"ip":"198.51.100.9"}"#,
        )
        .await;
        plane
            .whitelist("2001:db8::1".parse().unwrap())
            .await
            .unwrap();
        plane
            .dns_set("198.51.100.9".parse().unwrap())
            .await
            .unwrap();
        assert!(plane
            .dns_clear("198.51.100.9".parse().unwrap())
            .await
            .unwrap());
        let seen: Vec<(String, Value)> = log
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.path.clone(), serde_json::from_slice(&s.body).unwrap()))
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "/compute/whitelist".to_string(),
                    json!({"ip": "2001:db8::1"})
                ),
                (
                    "/compute/dns/set".to_string(),
                    json!({"ip": "198.51.100.9"})
                ),
                (
                    "/compute/dns/clear".to_string(),
                    json!({"ip": "198.51.100.9"})
                ),
            ]
        );
        let (plane, log) = serve(200, INSTANCE).await;
        plane.stop(&id("i-1")).await.unwrap();
        plane.reboot(&id("i-2")).await.unwrap();
        plane.terminate(&id("i-3")).await.unwrap();
        plane.start(&id("i-4"), None).await.unwrap();
        let paths: Vec<_> = log.lock().unwrap().iter().map(|s| s.path.clone()).collect();
        assert_eq!(
            paths,
            [
                "/compute/stop",
                "/compute/reboot",
                "/compute/terminate",
                "/compute/start"
            ]
        );
        // start without an ip leaves it out
        let last = log.lock().unwrap()[3].body.clone();
        assert_eq!(
            serde_json::from_slice::<Value>(&last).unwrap(),
            json!({"instance_id": "i-4"})
        );
    }

    #[tokio::test]
    async fn what_plap_ec2_refuses_with_is_what_the_caller_gets_told() {
        let status = |code: u16, body: &'static str| async move {
            let (plane, _) = serve(code, body).await;
            plane.status(&id("i-1")).await.unwrap_err()
        };
        assert!(
            matches!(status(400, r#"{"error":"unknown instance"}"#).await, DomainError::ValidationError(m) if m == "unknown instance")
        );
        assert!(matches!(
            status(401, r#"{"error":"unauthorized"}"#).await,
            DomainError::NotAllowed(_)
        ));
        assert!(matches!(
            status(403, r#"{"error":"forbidden"}"#).await,
            DomainError::NotAllowed(_)
        ));
        assert!(
            matches!(status(500, r#"{"error":"internal error"}"#).await, DomainError::ApiError(m) if m.contains("internal error"))
        );
        // an answer that isn't plap-ec2's: a gateway page, or garbage with a 200
        assert!(
            matches!(status(502, "<html>Bad Gateway</html>").await, DomainError::ApiError(m) if m.contains("Bad Gateway"))
        );
        assert!(matches!(
            status(200, "not json").await,
            DomainError::ApiError(_)
        ));
        assert!(matches!(
            status(200, r#"{"instance":{"id":"i-1"}}"#).await,
            DomainError::ApiError(_)
        ));
    }

    #[tokio::test]
    async fn a_service_that_cannot_be_reached_is_a_connection_error() {
        // a port that was open a moment ago and isn't any more
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = URL(format!("http://{}", listener.local_addr().unwrap()));
        drop(listener);
        let plane = PlapEc2::new(
            reqwest::Client::new(),
            &url,
            &EthPriv::try_from(PRIVKEY).unwrap(),
            &Eth0x::eth(ADDRESS).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            plane.list().await,
            Err(DomainError::HttpConnectionFailed(_))
        ));
    }
}

use std::net::IpAddr;

use domain::{
    commands::ssh::{HostKey, SshProvider},
    worker::{startup::DashProfile, Engine, WorkerInstanceId, WorkerStatus},
};
use pkg::{
    auth::claims::{WorkerId, JWT},
    json_type,
    types::time::{Second, Timestamp},
};
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// How the api logs in. **A password is a secret**: it is used once, and it is in no log, no
/// error and no response (`Debug` is written by hand). The key is not in the request: it is
/// the one kept for `provider`.
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum InitSshLogin {
    Password {
        username: String,
        password: String,
    },
    /// log in as `username` with the private key kept for the provider (`SshKeys`)
    Key {
        username: String,
    },
}

impl std::fmt::Debug for InitSshLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InitSshLogin::Password { username, .. } => f
                .debug_struct("Password")
                .field("username", username)
                .field("password", &"<redacted>")
                .finish(),
            InitSshLogin::Key { username } => {
                f.debug_struct("Key").field("username", username).finish()
            }
        }
    }
}

/// How to reach a machine whose vendor has no api to ask. The key is never in it
/// (`InitSshLogin`).
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SshAccess {
    pub ip: IpAddr,
    pub port: u16,
    pub login: InitSshLogin,
    #[serde(default)]
    pub host_key: Option<HostKey>,
}

/// Body of `POST /hq/workers/init`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InitWorkerPayload {
    pub profile: DashProfile,
    pub vendor: SshProvider,
    pub instance_id: WorkerInstanceId,
    /// absent: ask the vendor's api, which only dash has
    #[serde(default)]
    pub ssh: Option<SshAccess>,
}
json_type!(InitWorkerPayload);

/// Body of `POST /hq/workers/renew`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RenewWorkerPayload {
    /// a held slot, as `list` shows it; its row says whose machine it is
    pub worker: WorkerId,
    /// for a vendor other than dash: the api keeps no address or login
    #[serde(default)]
    pub ssh: Option<SshAccess>,
}
json_type!(RenewWorkerPayload);

/// What init and renew answer. The token is the machine's: it is not in here.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkerLeaseResponse {
    pub worker: WorkerId,
    pub engine: Engine,
    /// unix seconds
    pub expires_at: Timestamp,
    pub inactivity_tolerance: Second,
}
impl DTO for WorkerLeaseResponse {}

/// Body of `POST /hq/workers/reset`.
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ResetWorkerPayload {
    /// `None` (`{}`): every held slot
    #[serde(default)]
    pub worker: Option<WorkerId>,
}
json_type!(ResetWorkerPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ResetWorkerResponse {
    pub freed: Vec<WorkerId>,
}
impl DTO for ResetWorkerResponse {}

/// One slot, for the control page.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkerSlot {
    pub worker: WorkerId,
    pub engine: Engine,
    pub status: WorkerStatus,
    /// these four are `None` for a free slot
    pub vendor: Option<SshProvider>,
    pub instance_id: Option<WorkerInstanceId>,
    /// when its lifetime ends, unix seconds
    pub expires_at: Option<Timestamp>,
    /// set at the claim, then by the box's work and uploads; unix seconds
    pub last_activity: Option<Timestamp>,
}

/// `POST /hq/workers/list`: every slot, by id.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ListWorkerResponse {
    pub slots: Vec<WorkerSlot>,
}
impl DTO for ListWorkerResponse {}

/// A running dash machine, for the owner to pick. All but the id is `None` when dash doesn't say.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DashMachine {
    pub instance_id: WorkerInstanceId,
    pub name: Option<String>,
    /// the product it was rented as, e.g. its GPU
    pub product: Option<String>,
    /// dash's word for how it is billed
    pub billing: Option<String>,
    pub gpu_count: Option<u32>,
    pub vram_gb: Option<u32>,
    pub hourly_cents: Option<u64>,
}

/// `GET /hq/workers/dash/instances`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ListDashMachinesResponse {
    pub machines: Vec<DashMachine>,
}
impl DTO for ListDashMachinesResponse {}

/// Body of `POST /hq/workers/token`: the owner asks for a token of one of their own machines.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MintWorkerTokenPayload {
    /// a slot of the `local` platform, e.g. the row of the owner's PC
    pub name: WorkerId,
}
json_type!(MintWorkerTokenPayload);

/// **It holds a token: no `Debug`** (`JWT` prints in full), so it can't reach a log by accident.
#[derive(Serialize, Deserialize, Clone)]
pub struct MintWorkerTokenResponse {
    /// goes into the machine's `WORKER_TOKEN`
    pub token: JWT,
    /// unix seconds
    pub expires_at: Timestamp,
}
impl DTO for MintWorkerTokenResponse {}

#[cfg(test)]
mod tests {
    use super::*;

    // the bodies of the requests in `bruno/plap-api/workers/`
    const INIT_DASH: &str = r#"{
  "profile": "anima-4090",
  "vendor": "dash",
  "instance_id": "i-00000000-0000-0000-0000-000000000000"
}"#;
    const INIT_SSH: &str = r#"{
  "profile": "h3-rtx6000",
  "vendor": "rackloom",
  "instance_id": "box-1",
  "ssh": {
    "ip": "203.0.113.5",
    "port": 22,
    "login": { "key": { "username": "root" } }
  }
}"#;
    const RENEW: &str = r#"{
  "worker": "4090-1"
}"#;
    const RESET: &str = r#"{
  "worker": "b6000-1"
}"#;

    #[test]
    fn the_example_bodies_are_the_payloads() {
        let dash: InitWorkerPayload = serde_json::from_str(INIT_DASH).unwrap();
        assert!(dash.ssh.is_none());
        let ssh: InitWorkerPayload = serde_json::from_str(INIT_SSH).unwrap();
        assert!(ssh.ssh.is_some());
        serde_json::from_str::<RenewWorkerPayload>(RENEW).unwrap();
        let reset: ResetWorkerPayload = serde_json::from_str(RESET).unwrap();
        assert!(reset.worker.is_some());
        let all: ResetWorkerPayload = serde_json::from_str("{}").unwrap();
        assert!(all.worker.is_none());
    }
}

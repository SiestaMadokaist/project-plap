use pkg::{
    auth::claims::{WorkerId, WorkerInstanceId, JWT},
    json_type,
    types::{crypto::EthSign, time::Timestamp},
};
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Body of `POST /agents/external/startup` (public: the signature is the credential): exactly
/// what `./startup` prints, so the machine can post it as it got it.
///
/// `signature` is the creator's wallet over `pkg::auth::startup::startup_message(name, instance_id, iat)`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct StartupPayload {
    /// the slot to start, a worker row of the dash platform (e.g. `dash1`)
    pub name: WorkerId,
    /// the dash machine it is for (its instance id on dash). Written on the slot, and the only
    /// machine that slot gives its token to again
    pub instance_id: WorkerInstanceId,
    /// unix seconds, when it was signed; only good within `TICKET_WINDOW`
    pub iat: Timestamp,
    pub signature: EthSign,
}
json_type!(StartupPayload);

/// One file the machine downloads, from a presigned url of the private bucket.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct StartupFile {
    /// where the machine saves it, relative to its own folder; never absolute, never with `..`
    pub path: String,
    pub url: String,
    pub sha256: Option<String>,
}

/// Response of `POST /agents/external/startup`.
///
/// **It holds a token: no `Debug`** (`JWT` prints in full), so it can't reach a log by accident.
#[derive(Serialize, Deserialize, Clone)]
pub struct StartupResponse {
    /// the worker's token, for its slot and generation; `worker-external` takes it as `WORKER_TOKEN`
    pub token: JWT,
    /// when the token stops working, unix seconds: the machine's end of life
    pub expires_at: Timestamp,
    pub files: Vec<StartupFile>,
}
impl DTO for StartupResponse {}

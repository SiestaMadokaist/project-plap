use pkg::{
    auth::claims::{WorkerId, JWT},
    json_type,
    types::time::Timestamp,
};
use serde::{Deserialize, Serialize};

use crate::response::DTO;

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

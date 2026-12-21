//! What a worker asks the api for. Both are worker routes.

use domain::commands::{command::ActionId, transfer::TransferJob};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Answer of `POST /hq/work/next` (no body). No `Debug`: the job holds a signed url.
#[derive(Serialize, Deserialize, Clone)]
pub struct NextWorkResponse {
    /// `None`: nothing to do
    pub job: Option<TransferJob>,
}
impl DTO for NextWorkResponse {}

/// Body of `POST /hq/work/finish`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FinishWorkPayload {
    pub action_id: ActionId,
    /// `None`: the file is in place. Otherwise why it is not, and it will not be tried again.
    /// Never a url: this is stored and shown.
    pub error: Option<String>,
}
json_type!(FinishWorkPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FinishWorkResponse {}
impl DTO for FinishWorkResponse {}

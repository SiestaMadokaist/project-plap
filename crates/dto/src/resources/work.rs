//! What a worker asks the api for. Both are worker routes.

use domain::commands::{command::ActionId, job::Job};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Answer of `POST /hq/work/next` (no body). No `Debug`: a download holds a signed url.
#[derive(Serialize, Deserialize, Clone)]
pub struct NextWorkResponse {
    /// `None`: nothing to do
    pub job: Option<Job>,
}
impl DTO for NextWorkResponse {}

/// Body of `POST /hq/work/finish`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FinishWorkPayload {
    pub action_id: ActionId,
    /// which task of the batch this was; 0 for a download. One that is not the command's next is
    /// ignored, so sending a finish twice can't skip a task
    pub step: usize,
    /// `None`: it is done. Otherwise why it is not, and it will not be tried again.
    /// Never a url: this is stored and shown.
    pub error: Option<String>,
}
json_type!(FinishWorkPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FinishWorkResponse {}
impl DTO for FinishWorkResponse {}

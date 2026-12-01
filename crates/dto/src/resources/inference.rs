use domain::{
    commands::command::{ActionId, CommandDomain},
    storyboard::prepared::Prepared,
};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Queue a batch of prepared tasks as a single inference command.
#[derive(Debug, Serialize, Deserialize)]
pub struct PushInferencePayload {
    pub action_id: ActionId,
    pub tasks: Vec<Prepared>,
    pub priority: u64,
}
json_type!(PushInferencePayload);

/// The queued command as persisted.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PushInferenceResponse {
    pub command: CommandDomain,
}
json_type!(PushInferenceResponse);
impl DTO for PushInferenceResponse {}

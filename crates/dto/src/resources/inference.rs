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

/// What came of the request: a command in the queue, or prompts sent straight to the server.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PushInferenceResponse {
    /// the queued command as persisted. None for i2v, which is not queued.
    pub command: Option<CommandDomain>,
    /// the prompts i2v sent to the server, one per task. Empty for a queued command.
    #[serde(default)]
    pub prompt_ids: Vec<String>,
}
json_type!(PushInferenceResponse);
impl DTO for PushInferenceResponse {}

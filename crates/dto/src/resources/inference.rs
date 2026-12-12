use domain::{
    commands::command::{ActionId, CommandDomain},
    storyboard::prepared::Prepared,
};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Queue a batch of tasks as a single inference command: the worker runs them one by one.
/// Any task can be queued, text to image or i2v.
#[derive(Debug, Serialize, Deserialize)]
pub struct QueueInferencePayload {
    pub action_id: ActionId,
    pub tasks: Vec<Prepared>,
    pub priority: u64,
}
json_type!(QueueInferencePayload);

/// The queued command as persisted.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct QueueInferenceResponse {
    pub command: CommandDomain,
}
json_type!(QueueInferenceResponse);
impl DTO for QueueInferenceResponse {}

/// Send tasks straight to the GPU server, with no queue and no command to watch: the output
/// shows up in the user's folder when it is made.
#[derive(Debug, Serialize, Deserialize)]
pub struct CallInferencePayload {
    pub tasks: Vec<Prepared>,
}
json_type!(CallInferencePayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CallInferenceResponse {
    /// what the server was sent, one per task
    pub prompt_ids: Vec<String>,
}
json_type!(CallInferenceResponse);
impl DTO for CallInferenceResponse {}

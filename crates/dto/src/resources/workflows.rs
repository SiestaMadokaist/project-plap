use domain::storage::StoragePath;
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Which kind of workflow: each has its own folder.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WorkflowKind {
    /// text to image
    T2i,
    /// image to video
    I2v,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowListPayload {
    pub kind: WorkflowKind,
}
json_type!(WorkflowListPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowListResponse {
    /// e.g. `workflows/t2i/anima.json`: what a task's `wf_path` takes. Sorted.
    pub workflows: Vec<StoragePath>,
}
json_type!(WorkflowListResponse);
impl DTO for WorkflowListResponse {}

/// The models the logged-in user may run: what a model slot's dropdown chooses from.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UserModelsResponse {
    /// a slot takes the ones with its `loader` and `family`
    pub models: Vec<domain::user::AllowedModel>,
}
json_type!(UserModelsResponse);
impl DTO for UserModelsResponse {}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowMetaPayload {
    /// one of the paths `/workflows/list` gives
    pub path: StoragePath,
}
json_type!(WorkflowMetaPayload);

/// What a workflow needs picked: its label and model slots. Never its nodes.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowMetaResponse(pub pkg::comfy::workflow::template::WorkflowMeta);
json_type!(WorkflowMetaResponse);
impl DTO for WorkflowMetaResponse {}

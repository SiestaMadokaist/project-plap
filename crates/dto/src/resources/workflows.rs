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

use domain::storyboard::workflow::WorkflowName;
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

pub use domain::storyboard::workflow::WorkflowKind;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowListPayload {
    pub kind: WorkflowKind,
}
json_type!(WorkflowListPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowListResponse {
    /// the workflows of the asked kind, by name (`portrait`), sorted: any of them can be used by a
    /// task of that kind
    pub workflows: Vec<WorkflowName>,
}
json_type!(WorkflowListResponse);
impl DTO for WorkflowListResponse {}

/// `{ "kind": "t2i", "name": "portrait" }`, as `/workflows/list` gives them
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowMetaPayload {
    pub kind: WorkflowKind,
    pub name: WorkflowName,
}
json_type!(WorkflowMetaPayload);

/// Body of `POST /workflows/expand`, a worker route: the whole of one workflow. The kind and the
/// validated name are all that is taken, so no other file can be asked for.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowExpandPayload {
    pub kind: WorkflowKind,
    pub name: WorkflowName,
}
json_type!(WorkflowExpandPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowExpandResponse {
    /// the file as stored: `{ "meta", "nodes" }`
    pub json: String,
}
json_type!(WorkflowExpandResponse);
impl DTO for WorkflowExpandResponse {}

/// What a workflow needs picked: its label and model slots. Never its nodes.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowMetaResponse(pub pkg::comfy::workflow::template::WorkflowMeta);
json_type!(WorkflowMetaResponse);
impl DTO for WorkflowMetaResponse {}

/// The models the logged-in user may run: what a model slot's dropdown chooses from.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UserModelsResponse {
    /// a slot takes the ones with its `loader` and `family`
    pub models: Vec<domain::user::AllowedModel>,
}
json_type!(UserModelsResponse);
impl DTO for UserModelsResponse {}

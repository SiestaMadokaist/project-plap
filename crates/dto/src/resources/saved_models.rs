use domain::saved_model::{SavedModel, SavedModelId};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Body of `POST /hq/models/saved/add`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AddSavedModelPayload {
    #[serde(flatten)]
    pub id: SavedModelId,
    /// absent: what it had if saved before, else guessed from its base model
    #[serde(default)]
    pub family: Option<String>,
}
json_type!(AddSavedModelPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AddSavedModelResponse {
    pub model: SavedModel,
}
impl DTO for AddSavedModelResponse {}

/// `GET /hq/models/saved/list`: the caller's saved models, by name.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ListSavedModelsResponse {
    pub models: Vec<SavedModel>,
}
impl DTO for ListSavedModelsResponse {}

/// Body of `DELETE /hq/models/saved/delete`: forgets the entry. No file is deleted anywhere.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DeleteSavedModelPayload {
    #[serde(flatten)]
    pub id: SavedModelId,
}
json_type!(DeleteSavedModelPayload);

use domain::storyboard::inference::Medium;
use pkg::{json_type, prompt::base::Compiled};
use serde::{Deserialize, Serialize};

use crate::response::DTO;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RefinePayload {
    /// free-form scene description to be turned into a prompt
    pub scene: Compiled,
    /// what the prompt is for, which decides how the scene is rewritten
    pub medium: Medium,
}
json_type!(RefinePayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RefineResponse {
    pub prompt: Compiled,
}
json_type!(RefineResponse);
impl DTO for RefineResponse {}

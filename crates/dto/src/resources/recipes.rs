//! A user's Ollama recipes (`domain::recipe`). The owner is always the caller: no payload names one.

use domain::recipe::{Recipe, RecipeName};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// The names of the caller's recipes, sorted. Each recipe is read when it is picked.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListRecipesResponse {
    pub recipes: Vec<RecipeName>,
}
json_type!(ListRecipesResponse);
impl DTO for ListRecipesResponse {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadRecipePayload(pub RecipeName);
json_type!(ReadRecipePayload);
impl DTO for ReadRecipePayload {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadRecipeResponse(pub Recipe);
impl DTO for ReadRecipeResponse {}

/// Creates the recipe, or replaces the one of the same name. Answers `Placeholder`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriteRecipePayload(pub Recipe);
json_type!(WriteRecipePayload);
impl DTO for WriteRecipePayload {}

/// Answers `Placeholder`. A recipe that is not there is not an error.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteRecipePayload(pub RecipeName);
json_type!(DeleteRecipePayload);
impl DTO for DeleteRecipePayload {}

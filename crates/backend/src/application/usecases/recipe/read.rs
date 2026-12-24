use domain::{ctx::Context, errors::DomainError};
use dto::resources::recipes::{ReadRecipePayload, ReadRecipeResponse};
use pkg::trait_repos;

use crate::application::ports::{repository::container::HasRecipe, usecase::UsecaseAPI};

trait_repos!(RecipeReadRepo, HasRecipe);

/// One of the logged-in user's recipes. A guest is `NotAllowed`; `NotFound` if there is none.
pub struct RecipeReadSvc<'a, R: RecipeReadRepo> {
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: ReadRecipePayload,
}

impl<'a, R: RecipeReadRepo> RecipeReadSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: ReadRecipePayload) -> Self {
        Self {
            repos,
            ctx,
            payload,
        }
    }
}

impl<R: RecipeReadRepo> UsecaseAPI<ReadRecipeResponse> for RecipeReadSvc<'_, R> {
    async fn exec(&self) -> Result<ReadRecipeResponse, DomainError> {
        todo!("recipe: read one of the caller's")
    }
}

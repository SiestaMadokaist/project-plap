use domain::{ctx::Context, errors::DomainError};
use dto::{resources::recipes::DeleteRecipePayload, response::Placeholder};
use pkg::trait_repos;

use crate::application::ports::{repository::container::HasRecipe, usecase::UsecaseAPI};

trait_repos!(RecipeDeleteRepo, HasRecipe);

/// Deletes one of the logged-in user's recipes. A guest is `NotAllowed`. Idempotent.
pub struct RecipeDeleteSvc<'a, R: RecipeDeleteRepo> {
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: DeleteRecipePayload,
}

impl<'a, R: RecipeDeleteRepo> RecipeDeleteSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: DeleteRecipePayload) -> Self {
        Self {
            repos,
            ctx,
            payload,
        }
    }
}

impl<R: RecipeDeleteRepo> UsecaseAPI<Placeholder> for RecipeDeleteSvc<'_, R> {
    async fn exec(&self) -> Result<Placeholder, DomainError> {
        todo!("recipe: delete the caller's")
    }
}

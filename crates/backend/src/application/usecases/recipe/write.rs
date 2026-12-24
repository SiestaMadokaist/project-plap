use domain::{ctx::Context, errors::DomainError};
use dto::{resources::recipes::WriteRecipePayload, response::Placeholder};
use pkg::trait_repos;

use crate::application::ports::{repository::container::HasRecipe, usecase::UsecaseAPI};

trait_repos!(RecipeWriteRepo, HasRecipe);

/// Keeps the recipe under the logged-in user. A guest is `NotAllowed`; one that fails
/// `Recipe::validate` is refused before anything is written.
pub struct RecipeWriteSvc<'a, R: RecipeWriteRepo> {
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: WriteRecipePayload,
}

impl<'a, R: RecipeWriteRepo> RecipeWriteSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: WriteRecipePayload) -> Self {
        Self {
            repos,
            ctx,
            payload,
        }
    }
}

impl<R: RecipeWriteRepo> UsecaseAPI<Placeholder> for RecipeWriteSvc<'_, R> {
    async fn exec(&self) -> Result<Placeholder, DomainError> {
        todo!("recipe: validate, then write for the caller")
    }
}

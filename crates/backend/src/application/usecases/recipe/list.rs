use domain::{ctx::Context, errors::DomainError};
use dto::resources::recipes::ListRecipesResponse;
use pkg::trait_repos;

use crate::application::ports::{repository::container::HasRecipe, usecase::UsecaseAPI};

trait_repos!(RecipeListRepo, HasRecipe);

/// The logged-in user's recipe names. A guest is `NotAllowed`: the owner is the token's.
pub struct RecipeListSvc<'a, R: RecipeListRepo> {
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    ctx: &'a Context,
}

impl<'a, R: RecipeListRepo> RecipeListSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context) -> Self {
        Self { repos, ctx }
    }
}

impl<R: RecipeListRepo> UsecaseAPI<ListRecipesResponse> for RecipeListSvc<'_, R> {
    async fn exec(&self) -> Result<ListRecipesResponse, DomainError> {
        todo!("recipe: list the caller's")
    }
}

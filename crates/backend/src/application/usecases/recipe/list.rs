use domain::{ctx::Context, errors::DomainError};
use dto::resources::recipes::ListRecipesResponse;
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasRecipe, recipe::RecipeRepository},
    usecase::UsecaseAPI,
};

trait_repos!(RecipeListRepo, HasRecipe);

/// The logged-in user's recipe names. A guest is `NotAllowed`: the owner is the token's.
pub struct RecipeListSvc<'a, R: RecipeListRepo> {
    repos: &'a R,
    ctx: &'a Context,
}

impl<'a, R: RecipeListRepo> RecipeListSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context) -> Self {
        Self { repos, ctx }
    }
}

impl<R: RecipeListRepo> UsecaseAPI<ListRecipesResponse> for RecipeListSvc<'_, R> {
    async fn exec(&self) -> Result<ListRecipesResponse, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let recipes = self.repos.recipe().list(&auth.username).await?;
        Ok(ListRecipesResponse { recipes })
    }
}

#[cfg(test)]
mod tests {
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::time::Timestamp,
    };

    use super::*;
    use crate::application::ports::repository::recipe::MockRecipeRepository;

    struct Repos(MockRecipeRepository);
    impl HasRecipe for Repos {
        type Recipe = MockRecipeRepository;
        fn recipe(&self) -> &Self::Recipe {
            &self.0
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn alice() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    #[tokio::test]
    async fn lists_the_logged_in_users() {
        let mut repo = MockRecipeRepository::new();
        repo.expect_list()
            .withf(|owner| owner.0 == "alice")
            .once()
            .returning(|_| Ok(vec![]));
        assert!(RecipeListSvc::new(&Repos(repo), &alice())
            .exec()
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn a_guest_lists_nothing() {
        let guest = Context::guest(trace_id());
        let result = RecipeListSvc::new(&Repos(MockRecipeRepository::new()), &guest)
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

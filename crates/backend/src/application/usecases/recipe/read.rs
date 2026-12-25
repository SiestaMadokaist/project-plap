use domain::{ctx::Context, errors::DomainError};
use dto::resources::recipes::{ReadRecipePayload, ReadRecipeResponse};
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasRecipe, recipe::RecipeRepository},
    usecase::UsecaseAPI,
};

trait_repos!(RecipeReadRepo, HasRecipe);

/// One of the logged-in user's recipes. A guest is `NotAllowed`; `NotFound` if there is none.
pub struct RecipeReadSvc<'a, R: RecipeReadRepo> {
    repos: &'a R,
    ctx: &'a Context,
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
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let recipe = self
            .repos
            .recipe()
            .get(&auth.username, &self.payload.0)
            .await?;
        Ok(ReadRecipeResponse(recipe))
    }
}

#[cfg(test)]
mod tests {
    use domain::recipe::RecipeName;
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

    fn payload() -> ReadRecipePayload {
        ReadRecipePayload(RecipeName("caption".into()))
    }

    #[tokio::test]
    async fn reads_the_asked_recipe_of_the_logged_in_user() {
        let mut repo = MockRecipeRepository::new();
        repo.expect_get()
            .withf(|owner, name| owner.0 == "alice" && name.0 == "caption")
            .once()
            .returning(|_, _| Err(DomainError::NotFound));
        let result = RecipeReadSvc::new(&Repos(repo), &alice(), payload())
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotFound)));
    }

    #[tokio::test]
    async fn a_guest_reads_nothing() {
        let guest = Context::guest(trace_id());
        let result = RecipeReadSvc::new(&Repos(MockRecipeRepository::new()), &guest, payload())
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

use domain::{ctx::Context, errors::DomainError};
use dto::{resources::recipes::DeleteRecipePayload, response::Placeholder};
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasRecipe, recipe::RecipeRepository},
    usecase::UsecaseAPI,
};

trait_repos!(RecipeDeleteRepo, HasRecipe);

/// Deletes one of the logged-in user's recipes. A guest is `NotAllowed`. Idempotent.
pub struct RecipeDeleteSvc<'a, R: RecipeDeleteRepo> {
    repos: &'a R,
    ctx: &'a Context,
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
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        self.repos
            .recipe()
            .delete(&auth.username, &self.payload.0)
            .await?;
        Ok(Placeholder(200))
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

    fn payload() -> DeleteRecipePayload {
        DeleteRecipePayload(RecipeName("caption".into()))
    }

    #[tokio::test]
    async fn deletes_the_logged_in_users() {
        let mut repo = MockRecipeRepository::new();
        repo.expect_delete()
            .withf(|owner, name| owner.0 == "alice" && name.0 == "caption")
            .once()
            .returning(|_, _| Ok(()));
        let result = RecipeDeleteSvc::new(&Repos(repo), &alice(), payload())
            .exec()
            .await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn a_guest_deletes_nothing() {
        let guest = Context::guest(trace_id());
        let result = RecipeDeleteSvc::new(&Repos(MockRecipeRepository::new()), &guest, payload())
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

use domain::{ctx::Context, errors::DomainError};
use dto::{resources::recipes::WriteRecipePayload, response::Placeholder};
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasRecipe, recipe::RecipeRepository},
    usecase::UsecaseAPI,
};

trait_repos!(RecipeWriteRepo, HasRecipe);

/// Keeps the recipe under the logged-in user. A guest is `NotAllowed`; one that fails
/// `Recipe::validate` is refused before anything is written.
pub struct RecipeWriteSvc<'a, R: RecipeWriteRepo> {
    repos: &'a R,
    ctx: &'a Context,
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
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let recipe = &self.payload.0;
        recipe.validate()?;
        self.repos.recipe().write(&auth.username, recipe).await?;
        Ok(Placeholder(200))
    }
}

#[cfg(test)]
mod tests {
    use domain::recipe::{Recipe, RecipeName};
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

    fn payload(model: &str) -> WriteRecipePayload {
        WriteRecipePayload(Recipe {
            model_name: model.into(),
            ..Recipe {
                name: RecipeName("caption".into()),
                model_name: "qwen3:14b".into(),
                system_prompt: String::new(),
                user_prompt: String::new(),
                think: false,
                stream: true,
            }
        })
    }

    #[tokio::test]
    async fn writes_for_the_logged_in_user() {
        let mut repo = MockRecipeRepository::new();
        repo.expect_write()
            .withf(|owner, recipe| owner.0 == "alice" && recipe.name.0 == "caption")
            .once()
            .returning(|_, _| Ok(()));
        let result = RecipeWriteSvc::new(&Repos(repo), &alice(), payload("m"))
            .exec()
            .await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn an_invalid_one_and_a_guest_write_nothing() {
        let repos = Repos(MockRecipeRepository::new());
        let blank = RecipeWriteSvc::new(&repos, &alice(), payload(" "))
            .exec()
            .await;
        assert!(matches!(blank, Err(DomainError::ValidationError(_))));
        let guest = Context::guest(trace_id());
        let result = RecipeWriteSvc::new(&repos, &guest, payload("m"))
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

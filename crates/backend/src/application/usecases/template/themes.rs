use domain::{ctx::Context, errors::DomainError};
use dto::resources::templates::ThemesResponse;
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasStoryTemplate, story::StoryTemplateRepository},
    usecase::UsecaseAPI,
};

trait_repos!(TemplateThemesRepo, HasStoryTemplate);

/// The themes the logged-in user keeps stories in.
pub struct TemplateThemesSvc<'a, R: TemplateThemesRepo> {
    repos: &'a R,
    ctx: &'a Context,
}

impl<'a, R: TemplateThemesRepo> TemplateThemesSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context) -> Self {
        Self { repos, ctx }
    }
}

impl<R: TemplateThemesRepo> UsecaseAPI<ThemesResponse> for TemplateThemesSvc<'_, R> {
    async fn exec(&self) -> Result<ThemesResponse, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let themes = self.repos.story_template().themes(&auth.username).await?;
        Ok(ThemesResponse { themes })
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::workflow::Theme;
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::time::Timestamp,
    };

    use super::*;
    use crate::application::ports::repository::story::MockStoryTemplateRepository;

    struct Repos(MockStoryTemplateRepository);

    impl HasStoryTemplate for Repos {
        type StoryTemplate = MockStoryTemplateRepository;
        fn story_template(&self) -> &Self::StoryTemplate {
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

    fn theme(name: &str) -> Theme {
        Theme::try_from(name.to_string()).unwrap()
    }

    #[tokio::test]
    async fn lists_the_themes_of_the_logged_in_user() -> Result<(), DomainError> {
        let mut repo = MockStoryTemplateRepository::new();
        repo.expect_themes()
            .withf(|owner| owner.0 == "alice")
            .once()
            .returning(|_| Ok(vec![theme("beach-vacation"), theme("city-night")]));
        let found = TemplateThemesSvc::new(&Repos(repo), &alice())
            .exec()
            .await?;
        let wire = serde_json::to_value(&found)?;
        assert_eq!(
            wire,
            serde_json::json!({"themes": ["beach-vacation", "city-night"]})
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_guest_has_no_themes() {
        let guest = Context::guest(trace_id());
        let result = TemplateThemesSvc::new(&Repos(MockStoryTemplateRepository::new()), &guest)
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

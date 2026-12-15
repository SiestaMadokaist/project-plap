use domain::{ctx::Context, errors::DomainError};
use dto::resources::{
    list::ListResponse,
    templates::{ListStoryTemplate, ListTemplatePayload},
};
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasStoryTemplate, story::StoryTemplateRepository},
    usecase::UsecaseAPI,
};

trait_repos!(TemplateListRepo, HasStoryTemplate);

/// The stories of one of the logged-in user's themes.
pub struct TemplateListSvc<'a, R: TemplateListRepo> {
    repos: &'a R,
    ctx: &'a Context,
    payload: ListTemplatePayload,
}

impl<'a, R: TemplateListRepo> TemplateListSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: ListTemplatePayload) -> Self {
        Self {
            repos,
            ctx,
            payload,
        }
    }
}

impl<'a, R: TemplateListRepo> UsecaseAPI<ListStoryTemplate> for TemplateListSvc<'a, R> {
    async fn exec(&self) -> Result<ListStoryTemplate, DomainError> {
        let repo = self.repos.story_template();
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let stories = repo.list(&auth.username, &self.payload.theme).await?;
        Ok(ListResponse::simple(stories))
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::{storyline::StorylineId, workflow::Theme};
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

    fn id(theme: &str, name: &str) -> StorylineId {
        StorylineId::from_file(&format!("{theme}/{name}.json")).unwrap()
    }

    #[tokio::test]
    async fn lists_the_asked_theme_of_the_logged_in_user() -> Result<(), DomainError> {
        let mut repo = MockStoryTemplateRepository::new();
        repo.expect_list()
            .withf(|owner, theme| owner.0 == "alice" && theme.0 == "beach")
            .once()
            .returning(|_, _| Ok(vec![id("beach", "v1.i2v"), id("beach", "v1.t2i")]));
        let payload = ListTemplatePayload {
            theme: theme("beach"),
        };
        let listed = TemplateListSvc::new(&Repos(repo), &alice(), payload)
            .exec()
            .await?;
        assert_eq!(listed.list.len(), 2);
        Ok(())
    }

    #[tokio::test]
    async fn a_guest_lists_nothing() {
        let payload = ListTemplatePayload {
            theme: theme("beach"),
        };
        let guest = Context::guest(trace_id());
        // a repository without expectations panics if asked
        let result =
            TemplateListSvc::new(&Repos(MockStoryTemplateRepository::new()), &guest, payload)
                .exec()
                .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

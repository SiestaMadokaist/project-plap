use domain::{ctx::Context, errors::DomainError};
use dto::{resources::templates::WriteTemplatePayload, response::Placeholder};
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasStoryTemplate, story::StoryTemplateRepository},
    usecase::UsecaseAPI,
};

trait_repos!(TemplateWriteRepo, HasStoryTemplate);
pub struct TemplateWriteSvc<'a, R: TemplateWriteRepo> {
    repos: &'a R,
    ctx: &'a Context,
    payload: WriteTemplatePayload,
}

impl<'a, R: TemplateWriteRepo> TemplateWriteSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: WriteTemplatePayload) -> Self {
        Self {
            repos,
            ctx,
            payload,
        }
    }
}

impl<'a, R: TemplateWriteRepo> UsecaseAPI<Placeholder> for TemplateWriteSvc<'a, R> {
    async fn exec(&self) -> Result<Placeholder, domain::errors::DomainError> {
        let repo = self.repos.story_template();
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let story = &self.payload.0;
        // the kind in the id is the story's own
        if story.id.kind() != story.tipe.kind() {
            return Err(DomainError::ValidationError(format!(
                "{} is named as a {} story but is a {} one",
                story.id,
                story.id.kind().suffix(),
                story.tipe.kind().suffix()
            )));
        }
        repo.write(&auth.username, story).await?;
        Ok(Placeholder(200))
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::storyline::{Storyline, StorylineId, StorylineType};
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        prompt::base::Params,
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

    fn alice() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(
            claims,
            TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4()),
        )
    }

    fn story(file: &str, tipe: StorylineType) -> Storyline {
        Storyline {
            id: StorylineId::from_file(file).unwrap(),
            tipe,
            models: Default::default(),
            workflow: None,
            scenes: vec![],
            params: Params::new(),
        }
    }

    async fn write(repo: MockStoryTemplateRepository, story: Storyline) -> Result<(), DomainError> {
        TemplateWriteSvc::new(&Repos(repo), &alice(), WriteTemplatePayload(story))
            .exec()
            .await
            .map(|_| ())
    }

    #[tokio::test]
    async fn a_story_is_kept_under_its_theme_and_name() {
        let mut repo = MockStoryTemplateRepository::new();
        repo.expect_write()
            .withf(|owner, story| owner.0 == "alice" && story.id.file() == "beach/v1.i2v.json")
            .once()
            .returning(|_, story| Ok(story.clone()));
        write(repo, story("beach/v1.i2v.json", StorylineType::I2V))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn the_kind_in_the_name_must_be_the_stories_own_kind() {
        for (file, tipe) in [
            ("beach/v1.t2i.json", StorylineType::I2V),
            ("beach/v1.i2v.json", StorylineType::T2I),
        ] {
            // a repository without expectations panics if written to
            let result = write(MockStoryTemplateRepository::new(), story(file, tipe)).await;
            assert!(
                matches!(result, Err(DomainError::ValidationError(_))),
                "{file}"
            );
        }
    }
}

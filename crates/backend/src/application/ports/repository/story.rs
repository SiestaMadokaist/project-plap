use domain::{
    errors::DomainError,
    storyboard::{StoryTemplateId, Storyboard},
};
use pkg::auth::claims::Username;

#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait StoryTemplateRepository {
    async fn list(
        &self,
        owner: &Username,
        recursive: bool,
    ) -> Result<Vec<StoryTemplateId>, DomainError>;

    async fn get(&self, owner: &Username, id: &StoryTemplateId) -> Result<Storyboard, DomainError>;

    async fn write(
        &self,
        owner: &Username,
        payload: &Storyboard,
    ) -> Result<Storyboard, DomainError>;

    async fn delete(&self, owner: &Username, id: &StoryTemplateId) -> Result<(), DomainError>;
}

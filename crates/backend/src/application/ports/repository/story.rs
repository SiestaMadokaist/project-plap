use domain::{
    errors::DomainError,
    storyboard::{
        storyline::{Storyline, StorylineId},
        workflow::Theme,
    },
};
use pkg::auth::claims::Username;

#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait StoryTemplateRepository {
    /// the themes `owner` has stories in
    async fn themes(&self, owner: &Username) -> Result<Vec<Theme>, DomainError>;

    /// the stories of one theme
    async fn list(&self, owner: &Username, theme: &Theme) -> Result<Vec<StorylineId>, DomainError>;

    async fn get(&self, owner: &Username, id: &StorylineId) -> Result<Storyline, DomainError>;

    async fn write(&self, owner: &Username, payload: &Storyline) -> Result<Storyline, DomainError>;

    async fn delete(&self, owner: &Username, id: &StorylineId) -> Result<(), DomainError>;
}

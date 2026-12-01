use domain::{errors::DomainError, storyboard::inference::Medium};

#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait RefinerClient {
    /// Turns a free-form scene description into a prompt for `medium`.
    async fn refine(&self, medium: Medium, scene: &str) -> Result<String, DomainError>;
}

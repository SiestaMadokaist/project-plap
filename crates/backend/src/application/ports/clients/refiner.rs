use domain::errors::DomainError;

#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait RefinerClient {
    /// Turns a free-form scene description into an image prompt.
    async fn refine(&self, scene: &str) -> Result<String, DomainError>;
}

use std::sync::Arc;

use domain::{errors::DomainError, storyboard};
use pkg::{comfy, macros::id_type};

// chosen by the caller before submitting, so a prompt can be found again later,
// even after the worker restarts. Must be a UUID.
id_type!(PromptId);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptStatus {
    /// neither queued nor finished: never submitted, or the server forgot it.
    Unknown,
    /// waiting or running
    Queued,
    Succeeded,
    /// finished without success, with the reason
    Failed(String),
}

/// An `Err` of `HttpConnectionFailed` means "try again later", any other error
/// means retrying the same request is pointless.
///
/// `Send + Sync`, with `Send` futures: the api calls it from request handlers, which
/// axum runs on any thread.
#[cfg_attr(test, mockall::automock)]
#[async_trait::async_trait]
pub trait DiffusionClient: Send + Sync {
    /// queue `params` under `id`, without waiting for the result.
    async fn submit(
        &self,
        id: &PromptId,
        params: &storyboard::prepared::Prepared,
        workflow: &Option<comfy::workflow::api::PromptNodes>,
    ) -> Result<(), DomainError>;

    async fn status(&self, id: &PromptId) -> Result<PromptStatus, DomainError>;
}

// Lets a `Box<dyn DiffusionClient>` be built from an `Arc<T>` without cloning `T`
// itself — needed when the same client instance is shared (e.g. a mock with
// expectations set once, boxed on every `diffusion()` call).
#[async_trait::async_trait]
impl<T: DiffusionClient> DiffusionClient for Arc<T> {
    async fn submit(
        &self,
        id: &PromptId,
        params: &storyboard::prepared::Prepared,
        workflow: &Option<comfy::workflow::api::PromptNodes>,
    ) -> Result<(), DomainError> {
        self.as_ref().submit(id, params, workflow).await
    }

    async fn status(&self, id: &PromptId) -> Result<PromptStatus, DomainError> {
        self.as_ref().status(id).await
    }
}

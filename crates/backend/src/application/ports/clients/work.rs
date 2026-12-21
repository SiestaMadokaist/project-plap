//! The api, as a worker sees it for work.

use domain::{commands::job::Job, errors::DomainError};
use dto::resources::work::FinishWorkPayload;

/// `NotAllowed` from either is final: the worker's token is refused.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait WorkClient {
    async fn next(&self) -> Result<Option<Job>, DomainError>;
    async fn finish(&self, payload: &FinishWorkPayload) -> Result<(), DomainError>;
}

use domain::{commands::transfer::ResolvedModel, errors::DomainError};
use pkg::id::InferenceModelId;

/// Turns a civitai version into something a machine without the civitai key can download. The
/// api's side of a download: it fetches no file.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait ModelResolver {
    /// `NotFound`: civitai has no such version, and asking again will not help. Any other error is
    /// worth asking again. No error may hold the signed url or the key.
    async fn resolve(&self, version: &InferenceModelId) -> Result<ResolvedModel, DomainError>;
}

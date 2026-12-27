use domain::{errors::DomainError, saved_model::SavedModel};
use pkg::id::InferenceModelId;

/// What a civitai version is, to be saved (another vendor gets its own catalog). Apart from `ModelResolver`: it gives no url.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait ModelCatalog {
    /// `NotFound`: civitai has no such version. No error may hold the key.
    async fn describe(&self, version: &InferenceModelId) -> Result<SavedModel, DomainError>;
}

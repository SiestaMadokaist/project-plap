use domain::{
    errors::DomainError,
    saved_model::{SavedModel, SavedModelId},
};
use pkg::auth::claims::Username;

/// Each user's saved models. Nobody sees or deletes another's.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait SavedModelRepository {
    /// every one of `owner`'s, sorted by name
    async fn list(&self, owner: &Username) -> Result<Vec<SavedModel>, DomainError>;
    /// keeps it under its id, replacing what was there
    async fn put(&self, owner: &Username, model: &SavedModel) -> Result<(), DomainError>;
    /// one that isn't there is `Ok`
    async fn delete(&self, owner: &Username, id: &SavedModelId) -> Result<(), DomainError>;
}

use domain::{
    errors::DomainError,
    storyboard::preset::{Preset, PresetId},
};
use pkg::auth::claims::Username;

/// A user's presets. Scoped to the owner by the adapter, as the stories are: the key is always
/// `<owner>/presets/<category>/<name>.json`, so no name can reach another owner's.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait PresetRepository {
    /// the ids of `owner`'s presets, sorted by category, then name
    async fn list(&self, owner: &Username) -> Result<Vec<PresetId>, DomainError>;

    /// `DomainError::NotFound` if there is no such preset
    async fn get(&self, owner: &Username, id: &PresetId) -> Result<Preset, DomainError>;

    /// Creates it or replaces the one of that name, and gives back what was kept. A write over a
    /// preset read earlier is not detected: the last one wins.
    async fn write(&self, owner: &Username, preset: &Preset) -> Result<Preset, DomainError>;

    /// Idempotent: a preset that isn't there is `Ok`.
    async fn delete(&self, owner: &Username, id: &PresetId) -> Result<(), DomainError>;
}

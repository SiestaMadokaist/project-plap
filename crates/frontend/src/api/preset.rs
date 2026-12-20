use domain::{
    errors::DomainError,
    storyboard::preset::{Preset, PresetName},
};
use pkg::{auth::claims::JWT, types::strings::URL};

/// The caller's presets (`/story/presets*`), like `TemplateApi` is for stories. Every call is
/// the caller's own: the server takes the owner from the token.
///
/// Wire types are the `dto::resources::presets` ones; the paths are in
/// `AuthorizedRoute::{PresetList, PresetRead, PresetWrite, PresetDelete}`. All `POST`, all with the
/// `Authorization` header, as in `TemplateApi::send`.
#[derive(Clone)]
pub struct PresetApi {
    #[allow(dead_code)] // skeleton: nothing reads them until the calls are written
    auth: JWT,
    #[allow(dead_code)]
    host: URL,
}

#[allow(dead_code)] // skeleton: nothing calls it until the page is wired (planning/presets.md)
impl PresetApi {
    pub fn new(_auth: JWT, _host: URL) -> Self {
        todo!("presets: keep them")
    }

    /// The names of the caller's presets, sorted by name.
    pub async fn list(&self) -> Result<Vec<PresetName>, DomainError> {
        todo!("presets: POST /story/presets, ListPresetsResponse")
    }

    /// One preset. `NotFound` if it was deleted since the list.
    pub async fn read(&self, _name: PresetName) -> Result<Preset, DomainError> {
        todo!("presets: POST /story/presets/read, ReadPresetResponse")
    }

    /// Creates it, or replaces the one of the same name. The server refuses a preset that breaks
    /// `Preset::validate`: the form checks it too, so the user is told before the trip.
    pub async fn write(&self, _preset: Preset) -> Result<(), DomainError> {
        todo!("presets: POST /story/presets/create, Placeholder")
    }

    pub async fn delete(&self, _name: PresetName) -> Result<(), DomainError> {
        todo!("presets: POST /story/presets/delete, Placeholder")
    }
}

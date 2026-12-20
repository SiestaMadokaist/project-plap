use domain::{
    errors::DomainError,
    storyboard::preset::{Preset, PresetId},
};
use dto::{
    resources::presets::{
        DeletePresetPayload, ListPresetsResponse, ReadPresetPayload, ReadPresetResponse,
        WritePresetPayload,
    },
    response::{Placeholder, Response},
};
use gloo_net::http::Request;
use pkg::{auth::claims::JWT, types::strings::URL};

/// The caller's presets (`/story/presets*`), like `TemplateApi` is for stories. Every call is
/// the caller's own: the server takes the owner from the token.
///
/// Wire types are the `dto::resources::presets` ones; the paths are in
/// `AuthorizedRoute::{PresetList, PresetRead, PresetWrite, PresetDelete}`. All `POST`, all with the
/// `Authorization` header, as in `TemplateApi::send`.
#[derive(Clone)]
pub struct PresetApi {
    auth: JWT,
    host: URL,
}

impl PresetApi {
    pub fn new(auth: JWT, host: URL) -> Self {
        Self { auth, host }
    }

    /// The ids of the caller's presets, sorted by category, then name.
    pub async fn list(&self) -> Result<Vec<PresetId>, DomainError> {
        let url = self.host.e("/story/presets");
        let builder = Request::post(&url.0)
            .build()
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self
            .send::<ListPresetsResponse>(builder)
            .await?
            .get()?
            .presets)
    }

    /// One preset. `NotFound` if it was deleted since the list.
    pub async fn read(&self, id: PresetId) -> Result<Preset, DomainError> {
        let url = self.host.e("/story/presets/read");
        let builder = Request::post(&url.0)
            .json(&ReadPresetPayload(id))
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self.send::<ReadPresetResponse>(builder).await?.get()?.0)
    }

    /// Creates it, or replaces the one of the same name. The server refuses a preset that breaks
    /// `Preset::validate`: the form checks it too, so the user is told before the trip.
    pub async fn write(&self, preset: Preset) -> Result<(), DomainError> {
        let url = self.host.e("/story/presets/create");
        let builder = Request::post(&url.0)
            .json(&WritePresetPayload(preset))
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<Placeholder>(builder).await?.get()?;
        Ok(())
    }

    pub async fn delete(&self, id: PresetId) -> Result<(), DomainError> {
        let url = self.host.e("/story/presets/delete");
        let builder = Request::post(&url.0)
            .json(&DeletePresetPayload(id))
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<Placeholder>(builder).await?.get()?;
        Ok(())
    }

    async fn send<D: dto::response::DTO>(&self, req: Request) -> Result<Response<D>, DomainError> {
        req.headers().set("Authorization", &self.auth.0);
        req.send()
            .await
            .map_err(|x| DomainError::HttpConnectionFailed(x.to_string()))?
            .json()
            .await
            .map_err(|x| DomainError::Serialize(x.to_string()))
    }
}

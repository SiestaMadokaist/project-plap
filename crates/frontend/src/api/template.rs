use domain::{
    errors::DomainError,
    storyboard::{
        storyline::{Storyline, StorylineId},
        workflow::Theme,
    },
};
use dto::{
    resources::templates::{
        DeleteTemplatePayload, ListStoryTemplate, ListTemplatePayload, ReadTemplatePayload,
        ReadTemplateResponse, ThemesResponse, WriteTemplatePayload,
    },
    response::{Placeholder, Response},
};
use gloo_net::http::Request;
use pkg::{auth::claims::JWT, types::strings::URL};

#[derive(Clone)]
pub struct TemplateApi {
    auth: JWT,
    host: URL,
}

impl TemplateApi {
    pub fn new(auth: JWT, host: URL) -> Self {
        Self { auth, host }
    }

    /// The themes the caller keeps templates in.
    pub async fn themes(&self) -> Result<Vec<Theme>, DomainError> {
        let url = self.host.e("/story/themes");
        let builder = Request::post(&url.0)
            .build()
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self.send::<ThemesResponse>(builder).await?.get()?.themes)
    }

    /// Ids of the caller's templates in `theme`.
    pub async fn list(&self, theme: Theme) -> Result<Vec<StorylineId>, DomainError> {
        let url = self.host.e("/story/templates");
        let builder = Request::post(&url.0)
            .json(&ListTemplatePayload { theme })
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self.send::<ListStoryTemplate>(builder).await?.get()?.list)
    }

    /// Fetch one template.
    pub async fn read(&self, id: StorylineId) -> Result<Storyline, DomainError> {
        let payload = ReadTemplatePayload(id);
        let url = self.host.e("/story/templates/read");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        let resp = self.send::<ReadTemplateResponse>(builder).await?.get()?;
        Ok(resp.0)
    }

    /// Write back an edited template — same `id` as [`Self::read`] returned,
    /// with `inferences` / `variables` changed as needed.
    pub async fn write(&self, storyline: Storyline) -> Result<(), DomainError> {
        let payload = WriteTemplatePayload(storyline);
        let url = self.host.e("/story/templates/create");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<Placeholder>(builder).await?.get()?;
        Ok(())
    }

    /// Delete one template.
    pub async fn delete(&self, id: StorylineId) -> Result<(), DomainError> {
        let payload = DeleteTemplatePayload(id);
        let url = self.host.e("/story/templates/delete");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<ListStoryTemplate>(builder).await?.get()?;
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

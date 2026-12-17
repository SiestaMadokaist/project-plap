//! Calls served by the worker. It still shares the API's URL, but is kept apart
//! from [`super::plap`] because it will stop running on AWS Lambda.

use domain::{errors::DomainError, storyboard::inference::Medium};
use dto::{resources::refiner, response::Response};
use gloo_net::http::Request;
use pkg::{auth::claims::JWT, prompt::base::Compiled, types::strings::URL};

use crate::cancel::Cancel;

#[derive(Clone)]
pub struct WorkerApi {
    auth: JWT,
    host: URL,
}

impl WorkerApi {
    pub fn new(auth: JWT, host: URL) -> Self {
        Self { auth, host }
    }

    /// Turn an evaluated scene into a prompt for `medium`. Slow: the backend
    /// waits on an LLM. `cancel` calls it off.
    pub async fn refine(
        &self,
        scene: Compiled,
        medium: Medium,
        cancel: &Cancel,
    ) -> Result<refiner::RefineResponse, DomainError> {
        let payload = refiner::RefinePayload { scene, medium };
        let url = self.host.e("/refiner/refine");
        let builder = Request::post(&url.0)
            .abort_signal(Some(&cancel.signal()))
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<refiner::RefineResponse>(builder).await?.get()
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

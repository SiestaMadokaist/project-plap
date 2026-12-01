use domain::errors::DomainError;
use dto::resources::refiner::{RefinePayload, RefineResponse};
use pkg::{macros::trait_clients, prompt::base::Compiled};

use crate::application::ports::{
    clients::{container::HasRefiner, refiner::RefinerClient},
    usecase::UsecaseAPI,
};

trait_clients!(RefineClients, HasRefiner);

pub struct RefineSvc<'a, C: RefineClients> {
    clients: &'a C,
    payload: RefinePayload,
}

impl<'a, C: RefineClients> RefineSvc<'a, C> {
    pub fn new(clients: &'a C, payload: RefinePayload) -> Self {
        Self { clients, payload }
    }
}

impl<C: RefineClients> UsecaseAPI<RefineResponse> for RefineSvc<'_, C> {
    async fn exec(&self) -> Result<RefineResponse, DomainError> {
        let scene = self.payload.scene.0.trim();
        if scene.is_empty() {
            return Err(DomainError::ValidationError(
                "scene must not be empty".into(),
            ));
        }
        let prompt = self.clients.refiner().refine(scene).await?;
        Ok(RefineResponse {
            prompt: Compiled(prompt),
        })
    }
}

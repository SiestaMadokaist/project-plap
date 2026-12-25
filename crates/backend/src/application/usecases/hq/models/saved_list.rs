use domain::{ctx::Context, errors::DomainError};
use dto::resources::saved_models::ListSavedModelsResponse;
use pkg::trait_repos;

use crate::application::ports::{
    repository::{
        container::{HasSavedModel, HasUser},
        saved_model::SavedModelRepository,
    },
    usecase::UsecaseAPI,
};

trait_repos!(ListSavedModelsRepos, HasUser, HasSavedModel);

/// `GET /hq/models/saved/list`: a creator, who gets only their own.
pub struct ListSavedModelsSvc<'a, R: ListSavedModelsRepos> {
    repos: &'a R,
    ctx: &'a Context,
}

impl<'a, R: ListSavedModelsRepos> ListSavedModelsSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context) -> Self {
        Self { repos, ctx }
    }
}

impl<R: ListSavedModelsRepos> UsecaseAPI<ListSavedModelsResponse> for ListSavedModelsSvc<'_, R> {
    async fn exec(&self) -> Result<ListSavedModelsResponse, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let models = self.repos.saved_model().list(&auth.username).await?;
        Ok(ListSavedModelsResponse { models })
    }
}

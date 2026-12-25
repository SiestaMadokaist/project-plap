use domain::{ctx::Context, errors::DomainError};
use dto::{resources::saved_models::DeleteSavedModelPayload, response::Placeholder};
use pkg::trait_repos;

use crate::application::ports::{
    repository::{
        container::{HasSavedModel, HasUser},
        saved_model::SavedModelRepository,
    },
    usecase::UsecaseAPI,
};

trait_repos!(DeleteSavedModelRepos, HasUser, HasSavedModel);

/// `DELETE /hq/models/saved/delete`: a creator, of their own entry only. Idempotent.
pub struct DeleteSavedModelSvc<'a, R: DeleteSavedModelRepos> {
    repos: &'a R,
    ctx: &'a Context,
    payload: DeleteSavedModelPayload,
}

impl<'a, R: DeleteSavedModelRepos> DeleteSavedModelSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: DeleteSavedModelPayload) -> Self {
        Self {
            repos,
            ctx,
            payload,
        }
    }
}

impl<R: DeleteSavedModelRepos> UsecaseAPI<Placeholder> for DeleteSavedModelSvc<'_, R> {
    async fn exec(&self) -> Result<Placeholder, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        self.repos
            .saved_model()
            .delete(&auth.username, &self.payload.id)
            .await?;
        Ok(Placeholder(200))
    }
}

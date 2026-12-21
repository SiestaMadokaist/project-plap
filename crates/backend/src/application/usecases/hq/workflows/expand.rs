use domain::{ctx::Context, errors::DomainError};
use dto::resources::workflows::{WorkflowExpandPayload, WorkflowExpandResponse};
use pkg::macros::trait_clients;

use crate::application::ports::{
    clients::{container::HasModelStorage, storage::StorageClient},
    usecase::UsecaseAPI,
};

trait_clients!(WorkflowExpandClients, HasModelStorage);

/// `POST /workflows/expand`, a worker route: only `ctx.worker()`. The whole workflow, nodes
/// included, which `meta` never gives a user.
///
/// Read from the storage every time, so an edit is seen; the worker does the caching.
pub struct WorkflowExpandSvc<'a, C: WorkflowExpandClients> {
    clients: &'a C,
    ctx: &'a Context,
    payload: WorkflowExpandPayload,
}

impl<'a, C: WorkflowExpandClients> WorkflowExpandSvc<'a, C> {
    pub fn new(clients: &'a C, ctx: &'a Context, payload: WorkflowExpandPayload) -> Self {
        Self {
            clients,
            ctx,
            payload,
        }
    }
}

impl<C: WorkflowExpandClients> UsecaseAPI<WorkflowExpandResponse> for WorkflowExpandSvc<'_, C> {
    async fn exec(&self) -> Result<WorkflowExpandResponse, DomainError> {
        if self.ctx.worker().is_none() {
            return Err(DomainError::NotAllowed(
                "only a worker can read a workflow".into(),
            ));
        }
        let path = self.payload.name.path(self.payload.kind);
        let json = self.clients.model_storage().read(&path).await?;
        Ok(WorkflowExpandResponse { json })
    }
}

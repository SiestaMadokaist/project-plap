use domain::{
    errors::DomainError,
    storyboard::workflow::{WorkflowKind, WorkflowName},
};
use pkg::comfy::workflow::template::WorkflowFile;

use super::storage::StorageClient;
use crate::application::usecases::hq::workflows::parse_workflow;

/// Where a worker gets the workflow of a task from: model storage for one with AWS keys, the api
/// for a box without.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait WorkflowSource {
    async fn workflow(
        &self,
        kind: WorkflowKind,
        name: &WorkflowName,
    ) -> Result<WorkflowFile, DomainError>;
}

/// model storage is one, read every time
impl<S: StorageClient> WorkflowSource for S {
    async fn workflow(
        &self,
        kind: WorkflowKind,
        name: &WorkflowName,
    ) -> Result<WorkflowFile, DomainError> {
        let path = name.path(kind);
        let json = self
            .read(&path)
            .await
            .inspect_err(|_| tracing::error!("failed to read {}", path))?;
        parse_workflow(&path, &json)
    }
}

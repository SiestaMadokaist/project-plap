use std::time::Duration;

use domain::{errors::DomainError, storyboard::prepared::Prepared};
use pkg::{comfy::workflow::template::WorkflowFile, macros::trait_clients};

use crate::application::{
    ports::clients::{
        container::{HasDiffusion, HasModelStorage},
        diffusions::{PromptId, PromptStatus},
        storage::StorageClient,
    },
    usecases::hq::workflows::parse_workflow,
};

/// how often a prompt may be sent again after the server forgot about it
const MAX_SUBMITS: u8 = 3;

trait_clients!(HandleInferenceClients, HasDiffusion, HasModelStorage);

/// runs one task to completion.
pub struct HandleInference<'a, C: HandleInferenceClients> {
    clients: &'a C,
    id: PromptId,
    task: &'a Prepared,
    poll_interval: Duration,
}

impl<'a, C: HandleInferenceClients> HandleInference<'a, C> {
    pub fn new(clients: &'a C, id: PromptId, task: &'a Prepared, poll_interval: Duration) -> Self {
        Self {
            clients,
            id,
            task,
            poll_interval,
        }
    }

    /// The task's workflow. The api checked its models when it was queued.
    async fn workflow(&self) -> Result<WorkflowFile, DomainError> {
        let Some(workflow) = &self.task.workflow else {
            return Err(DomainError::ValidationError(
                "the task names no workflow".into(),
            ));
        };
        let wf_path = workflow.path(self.task.args.workflow_kind());
        let json = self
            .clients
            .model_storage()
            .read(&wf_path)
            .await
            .inspect_err(|_| tracing::error!("failed to read {}", wf_path))?;
        parse_workflow(&wf_path, &json)
    }

    /// The prompt is only submitted if the server doesn't know it yet, so calling
    /// this again for the same id waits for the earlier submission instead of
    /// generating twice.
    pub async fn exec(&self) -> Result<(), DomainError> {
        let diffusion = self.clients.diffusion(self.task.args.workflow_kind());
        let mut submits = 0;
        loop {
            match diffusion.status(&self.id).await? {
                PromptStatus::Succeeded => return Ok(()),
                PromptStatus::Failed(reason) => return Err(DomainError::ApiError(reason)),
                PromptStatus::Queued => {}
                PromptStatus::Unknown if submits < MAX_SUBMITS => {
                    let workflow = self.workflow().await?;
                    diffusion.submit(&self.id, self.task, &workflow).await?;
                    submits += 1;
                }
                PromptStatus::Unknown => {
                    return Err(DomainError::ApiError(format!(
                        "prompt {} disappeared after {MAX_SUBMITS} submissions",
                        self.id
                    )))
                }
            }
            tokio::time::sleep(self.poll_interval).await;
        }
    }
}

use std::time::Duration;

use crate::application::{
    ports::{
        clients::{self, diffusions::PromptId, notification::NotificationClient},
        repository::{self, agent_command::AgentCommandRepository, error::RepositoryError},
    },
    usecases::agent::{h_inference::HandleInference, h_network::HandleNetwork},
};
use domain::{
    commands::{
        command::{Action, CommandDomain, CommandStage, Progression},
        inference::InferenceBatch,
        network::NetworkArgs,
    },
    errors::DomainError,
};
use pkg::macros::{trait_clients, trait_repos};

const POLL_INTERVAL: Duration = Duration::from_secs(1);

trait_clients!(
    CommandHandlerClients,
    clients::container::HasDiffusion,
    clients::container::HasModelStorage,
    clients::container::HasCivitai,
    clients::container::HasNotification
);
trait_repos!(CommandHandlerRepos, repository::container::HasAgentCommand);

/// failures that say nothing about the command itself: leave it queued.
fn is_retryable(e: &DomainError) -> bool {
    matches!(
        e,
        DomainError::HttpConnectionFailed(_)
            | DomainError::Disconnected(_)
            | DomainError::RateLimited
    )
}

pub struct CommandHandler<'a, R: CommandHandlerRepos, C: CommandHandlerClients> {
    repo: &'a R,
    clients: &'a C,
    params: CommandDomain,
}

impl<'a, R: CommandHandlerRepos, C: CommandHandlerClients> CommandHandler<'a, R, C> {
    pub fn new(repo: &'a R, clients: &'a C, params: CommandDomain) -> Self {
        CommandHandler {
            repo,
            clients,
            params,
        }
    }

    async fn record_progress(&self, progress: &Progression) -> Result<CommandStage, DomainError> {
        let agent_repo = self.repo.agent_command();
        let id = &self.params.action_id;
        tracing::info!("recording progress: {}", id);
        match agent_repo.set_progress(id, progress).await {
            Ok(updated) => Ok(updated.stage),
            // deleted while we were working on it
            Err(RepositoryError::NotFound(_)) => Ok(CommandStage::Cancelled),
            Err(e) => Err(e.into()),
        }
    }

    /// best effort: the outcome is recorded by now, so a failure is only logged.
    async fn notify(&self, message: &str) {
        if let Err(e) = self.clients.notification().notify(message).await {
            tracing::warn!("notification failed: {}", e);
        }
    }

    async fn handle_network(&self, args: &NetworkArgs) -> Result<CommandStage, DomainError> {
        let progress = self.params.progress.clone();
        let handler = HandleNetwork::new(self.clients, args, progress);
        let updated = handler.exec().await;
        let updated_json = serde_json::to_string_pretty(&updated)?;
        tracing::info!("recording updated progress: ```\n{}\n```", &updated_json);
        let command_stage = self.record_progress(&updated).await?;
        let json = serde_json::to_string_pretty(args)?;
        let message = format!("network request is {}.\n```{}```", command_stage, json);
        self.notify(&message).await;
        Ok(command_stage)
    }

    /// stable across restarts, different for a command queued again later.
    fn prompt_id(&self, index: usize) -> PromptId {
        let name = format!(
            "{}/{}/{}",
            self.params.action_id, self.params.created_at.0, index
        );
        let uuid = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, name.as_bytes());
        PromptId(uuid.to_string())
    }

    /// runs only the next task of the batch, so the queue is read again (and a
    /// priority change or deletion applies) before the one after it.
    async fn handle_inference(&self, batch: &InferenceBatch) -> Result<CommandStage, DomainError> {
        let mut progress = self.params.progress.clone();
        let index = progress.next_index();
        let total = batch.tasks.len();
        let result = match batch.tasks.get(index) {
            Some(task) => {
                let id = self.prompt_id(index);
                tracing::info!("running task {}/{} as prompt {}", index + 1, total, id);
                HandleInference::new(self.clients, id, task, POLL_INTERVAL)
                    .exec()
                    .await
            }
            None => Err(DomainError::ValidationError(format!(
                "there is no task at index {index}"
            ))),
        };
        let mut failure = String::new();
        match result {
            Ok(()) => progress.increment(),
            Err(e) if is_retryable(&e) => return Err(e),
            Err(e) => {
                tracing::error!("task {}/{} failed: {}", index + 1, total, e);
                failure = format!("\ntask {}/{}: {}", index + 1, total, e);
                progress.fail(&e);
            }
        }
        let stage = self.record_progress(&progress).await?;
        if matches!(stage, CommandStage::Completed | CommandStage::Failed) {
            let id = &self.params.action_id;
            self.notify(&format!("inference {id} is {stage}.{failure}"))
                .await;
        }
        Ok(stage)
    }

    /// recorded as failed, otherwise it would stay at the top of the queue.
    async fn handle_unsupported(&self) -> Result<CommandStage, DomainError> {
        let mut progress = self.params.progress.clone();
        progress.fail(&DomainError::NotImplemented);
        self.record_progress(&progress).await
    }

    pub async fn exec(&mut self) -> Result<CommandStage, DomainError> {
        let action = &self.params.action;
        match action {
            Action::Inference(batch) => self.handle_inference(batch).await,
            Action::Network(arg) => self.handle_network(arg).await,
            Action::Compute(_) => self.handle_unsupported().await,
        }
    }
}

#[cfg(test)]
mod tests;

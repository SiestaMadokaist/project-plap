use crate::application::{
    ports::repository::{agent_command::AgentCommandRepository, error::RepositoryError},
    usecases::agent::command_handler::{
        CommandHandler, CommandHandlerClients, CommandHandlerRepos,
    },
};
use domain::commands::command::CommandStage;
use pkg::types::time::Second;

pub struct CommandQ<'a, R: CommandHandlerRepos, C: CommandHandlerClients> {
    clients: &'a C,
    repos: &'a R,
    interval: Second,
}

impl<'a, R: CommandHandlerRepos, C: CommandHandlerClients> CommandQ<'a, R, C> {
    pub fn new(clients: &'a C, repos: &'a R, interval: Second) -> Self {
        Self {
            clients,
            repos,
            interval,
        }
    }

    /// takes one step of the most urgent unfinished command.
    pub async fn on_interval(&self) -> anyhow::Result<()> {
        let loader = self.repos.agent_command();
        // load 1 at a time, so that if priority is changed, the effect immediately applied
        // even if the task only partially done.
        // "lowest" priority score first
        // lowest mean earliest being put...
        // or, just some command with higher urgency.
        let listed = loader.by_stage(CommandStage::InProgress, 1).await?;
        let Some(listed) = listed.into_iter().next() else {
            return Ok(());
        };
        tracing::debug!("listed: {}", &listed.action_id);
        // the index behind `by_stage` lags behind writes: read the command itself
        // so that a finished task is never run again.
        let command = match loader.get(&listed.action_id).await {
            Ok(command) => command,
            Err(RepositoryError::NotFound(_)) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        if !matches!(command.stage, CommandStage::InProgress) {
            return Ok(());
        }
        let mut handler = CommandHandler::new(self.repos, self.clients, command);
        handler.exec().await?;
        Ok(())
    }

    /// never returns: an error leaves the command queued for the next round.
    pub async fn run(&self) {
        loop {
            tokio::time::sleep(self.interval.to_duration()).await;
            if let Err(e) = self.on_interval().await {
                tracing::warn!("queue step failed, will retry: {e:#}");
            }
        }
    }
}

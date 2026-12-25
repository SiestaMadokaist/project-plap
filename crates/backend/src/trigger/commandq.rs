use std::time::Duration;

use crate::application::{
    ports::clients::doorbell::Doorbell,
    ports::repository::{agent_command::AgentCommandRepository, error::RepositoryError},
    usecases::agent::command_handler::{
        CommandHandler, CommandHandlerClients, CommandHandlerRepos,
    },
};
use domain::commands::command::CommandStage;

/// the listing lags behind writes: how long until it is looked at again when it shows a finished one
const STALE_WAIT: Duration = Duration::from_secs(1);

/// what one look at the queue came to
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// a step was taken: there may be another right away
    Ran,
    /// the listed command was already over
    Stale,
    /// nothing is queued
    Idle,
}

pub struct CommandQ<'a, R: CommandHandlerRepos, C: CommandHandlerClients, D: Doorbell> {
    clients: &'a C,
    repos: &'a R,
    doorbell: D,
    /// the poll, for when nothing rings
    interval: Duration,
}

impl<'a, R: CommandHandlerRepos, C: CommandHandlerClients, D: Doorbell> CommandQ<'a, R, C, D> {
    pub fn new(clients: &'a C, repos: &'a R, doorbell: D, interval: Duration) -> Self {
        Self {
            clients,
            repos,
            doorbell,
            interval,
        }
    }

    /// takes one step of the most urgent unfinished command.
    pub async fn on_interval(&self) -> anyhow::Result<Step> {
        let loader = self.repos.agent_command();
        // load 1 at a time, so that if priority is changed, the effect immediately applied
        // even if the task only partially done.
        // "lowest" priority score first
        // lowest mean earliest being put...
        // or, just some command with higher urgency.
        let listed = loader.by_stage(CommandStage::InProgress, 1).await?;
        let Some(listed) = listed.into_iter().next() else {
            return Ok(Step::Idle);
        };
        tracing::debug!("listed: {}", &listed.action_id);
        // the index behind `by_stage` lags behind writes: read the command itself
        // so that a finished task is never run again.
        let command = match loader.get(&listed.action_id).await {
            Ok(command) => command,
            Err(RepositoryError::NotFound(_)) => return Ok(Step::Stale),
            Err(e) => return Err(e.into()),
        };
        if !matches!(command.stage, CommandStage::InProgress) {
            return Ok(Step::Stale);
        }
        let mut handler = CommandHandler::new(self.repos, self.clients, command);
        handler.exec().await?;
        Ok(Step::Ran)
    }

    /// never returns: an error leaves the command queued for the next ring or poll.
    pub async fn run(&mut self) {
        loop {
            match self.on_interval().await {
                Ok(Step::Ran) => continue,
                Ok(Step::Stale) => tokio::time::sleep(STALE_WAIT).await,
                Ok(Step::Idle) => self.wait().await,
                Err(e) => {
                    tracing::warn!("queue step failed, will retry: {e:#}");
                    self.wait().await;
                }
            }
        }
    }

    async fn wait(&mut self) {
        tokio::select! {
            _ = self.doorbell.ring() => {}
            () = tokio::time::sleep(self.interval) => {}
        }
    }
}

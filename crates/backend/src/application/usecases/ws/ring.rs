use domain::errors::DomainError;
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::container::HasPush, repository::container::HasWorkerRoom,
};

trait_clients!(RingClients, HasPush);
trait_repos!(RingRepos, HasWorkerRoom);

/// Sends `WorkerMessage::Work` to every worker listening. Best effort, as `NotifyNewFile`: the
/// caller only logs an error, because the command is queued already and the workers poll. Nothing
/// is looked up where pushing is not enabled (local runs). Gone and expired connections are
/// removed.
#[allow(dead_code)] // skeleton: nothing reads the fields yet
pub struct RingWorkers<'a, R: RingRepos, C: RingClients> {
    repos: &'a R,
    clients: &'a C,
    now: Timestamp,
}

impl<'a, R: RingRepos, C: RingClients> RingWorkers<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, now: Timestamp) -> Self {
        Self {
            repos,
            clients,
            now,
        }
    }

    pub async fn exec(&self) -> Result<(), DomainError> {
        todo!("ws: push WorkerMessage::Work to the worker room")
    }
}

use domain::errors::DomainError;
use dto::resources::ws::WorkerMessage;
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::{
        container::HasPush,
        push::{Delivery, PushClient},
    },
    repository::{container::HasWorkerRoom, worker_room::WorkerRoomRepository},
};

trait_clients!(RingClients, HasPush);
trait_repos!(RingRepos, HasWorkerRoom);

/// Sends `WorkerMessage::Work` to every worker listening. Best effort, as `NotifyNewFile`: the
/// caller only logs an error, because the command is queued already and the workers poll. Nothing
/// is looked up where pushing is not enabled (local runs). Gone and expired connections are
/// removed.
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
        let push = self.clients.push();
        if !push.enabled() {
            return Ok(());
        }
        let message = serde_json::to_vec(&WorkerMessage::Work)?;
        for connection in self.repos.worker_room().members().await? {
            // its token has run out: the TTL only removes it some time later
            if connection.expire_at.0 <= self.now.0 {
                continue;
            }
            // a gone one is left to the TTL: this usecase has no way to delete it
            match push.post(&connection.connection_id, &message).await {
                Ok(Delivery::Sent | Delivery::Gone) => {}
                Err(e) => tracing::warn!("ring to {} failed: {e}", connection.connection_id),
            }
        }
        Ok(())
    }
}

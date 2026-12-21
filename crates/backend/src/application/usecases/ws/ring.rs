use domain::{errors::DomainError, ws::ConnectionId};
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
    repository::{
        container::{HasWorkerRoom, HasWsConnection},
        worker_room::WorkerRoomRepository,
        ws_connection::WsConnectionRepository,
    },
};

trait_clients!(RingClients, HasPush);
// `HasWsConnection` only for `delete`, which goes by connection id and so works for a worker's too
trait_repos!(RingRepos, HasWorkerRoom, HasWsConnection);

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
                self.remove(&connection.connection_id).await;
                continue;
            }
            match push.post(&connection.connection_id, &message).await {
                Ok(Delivery::Sent) => {}
                Ok(Delivery::Gone) => self.remove(&connection.connection_id).await,
                Err(e) => tracing::warn!("ring to {} failed: {e}", connection.connection_id),
            }
        }
        Ok(())
    }

    /// failing to remove one never stops the ringing of the rest
    async fn remove(&self, id: &ConnectionId) {
        if let Err(e) = self.repos.ws_connection().delete(id).await {
            tracing::warn!("could not remove the connection {id}: {e}");
        }
    }
}

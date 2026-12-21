use domain::{errors::DomainError, ws::ConnectionId};
use pkg::{
    auth::claims::JWT,
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::container::HasWorkerTokenValidator, repository::container::HasWorkerRoom,
};

trait_clients!(ConnectWorkerClients, HasWorkerTokenValidator);
trait_repos!(ConnectWorkerRepos, HasWorkerRoom);

/// Joins a worker's connection to `WORKER_ROOM`. The `ws` Lambda tries this when the token is not
/// a user's.
///
/// Only the signature and expiry are checked, **not the slot's row**, so the `ws` Lambda needs no
/// more permissions. A replaced machine can still hear rings until its token runs out: a ring
/// carries nothing, and `next` does the full check.
///
/// `NotAllowed` for a token that is not a valid worker token. `expire_at` is the token's `exp`,
/// capped as `ConnectSvc` caps a user's.
#[allow(dead_code)] // skeleton: nothing reads the fields yet
pub struct ConnectWorkerSvc<'a, R: ConnectWorkerRepos, C: ConnectWorkerClients> {
    repos: &'a R,
    clients: &'a C,
    connection_id: ConnectionId,
    token: JWT,
    now: Timestamp,
}

impl<'a, R: ConnectWorkerRepos, C: ConnectWorkerClients> ConnectWorkerSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        connection_id: ConnectionId,
        token: JWT,
        now: Timestamp,
    ) -> Self {
        Self {
            repos,
            clients,
            connection_id,
            token,
            now,
        }
    }

    pub async fn exec(&self) -> Result<(), DomainError> {
        todo!("ws: validate the worker token, join the worker room")
    }
}

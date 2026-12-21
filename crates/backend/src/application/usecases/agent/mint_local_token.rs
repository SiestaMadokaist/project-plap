use domain::{errors::DomainError, worker::Platform};
use pkg::{
    auth::claims::{WorkerId, JWT},
    macros::{trait_clients, trait_repos},
    types::time::Second,
};

use crate::application::ports::{
    clients::{container::HasWorkerTokenIssuer, worker_token::WorkerTokenIssuer},
    repository::{container::HasWorker, worker::WorkerRepository},
};

trait_repos!(MintLocalTokenRepos, HasWorker);
trait_clients!(MintLocalTokenClients, HasWorkerTokenIssuer);

/// How long the PC worker's token lasts. It is minted again each time `worker-trusted` restarts.
pub const LOCAL_TOKEN_LIFETIME: Second = Second(86_400);

/// A token for a machine of ours that is not spawned (`Platform::Local`), for the generation its
/// slot is at. Not a `UsecaseAPI`: no route calls it, only the `mint-worker-token` command, on the
/// owner's machine.
///
/// # What it does
///
/// 1. `worker().get(slot)`. No such slot is `NotFound`.
/// 2. **Only `Local`**: any other platform is `NotAllowed`. A spawned machine's token comes from
///    the claim (spawn or startup), and one made here would skip it.
/// 3. `worker_token_issuer().issue(slot, generation, LOCAL_TOKEN_LIFETIME)`.
///
/// It writes nothing: the status of a `Local` slot is not looked at (`Worker::accepts`), and
/// bumping `generation` by hand is how its tokens are revoked. The token is a secret: never logged.
pub struct MintLocalToken<'a, R: MintLocalTokenRepos, C: MintLocalTokenClients> {
    repos: &'a R,
    clients: &'a C,
    slot: WorkerId,
}

impl<'a, R: MintLocalTokenRepos, C: MintLocalTokenClients> MintLocalToken<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, slot: WorkerId) -> Self {
        Self {
            repos,
            clients,
            slot,
        }
    }

    pub async fn exec(&self) -> Result<JWT, DomainError> {
        let worker = self.repos.worker().get(&self.slot).await?;
        if worker.platform != Platform::Local {
            return Err(DomainError::NotAllowed(format!(
                "a token is made by hand for a local slot only, {} is {}",
                self.slot.0, worker.platform
            )));
        }
        self.clients.worker_token_issuer().issue(
            &self.slot,
            worker.generation,
            LOCAL_TOKEN_LIFETIME,
        )
    }
}

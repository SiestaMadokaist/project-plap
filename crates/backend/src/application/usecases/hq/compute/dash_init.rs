use domain::{ctx::Context, errors::DomainError};
use dto::resources::dash::{InitDashPayload, InitDashResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::container::{
        HasDash, HasDashBootstrap, HasModelStorage, HasRemoteShell, HasWorkerTokenIssuer,
    },
    repository::container::{HasUser, HasWorker},
    usecase::UsecaseAPI,
};

trait_repos!(InitDashRepos, HasUser, HasWorker);
trait_clients!(
    InitDashClients,
    HasDash,
    HasRemoteShell,
    HasDashBootstrap,
    HasModelStorage,
    HasWorkerTokenIssuer
);

/// `POST /hq/compute/dash/init`: turns a rented dash machine into a worker, by giving it a slot, a
/// token and its files over ssh. The machine never asks the api for them.
///
/// # What it does, in this order (the order is the design)
///
/// 1. The owner only (`user().get(..).is_owner`), and `is_plain_instance_id`.
/// 2. `dash().ssh_endpoint(instance)`. Not `is_reachable()` is `Prerequisite("still booting")`:
///    nothing is written yet, and the caller tries again. **The api never waits for a boot.**
/// 3. `init_slot(worker().list(Dash), instance)`. `None` is `Conflict` (the limit). `Free` is
///    `worker().claim_slot(id, instance, now)`; `Held` writes nothing.
/// 4. `token_lifetime` (nothing left is refused), then `worker_token_issuer().issue(..)` for that
///    generation.
/// 5. The files: `MANIFEST_PATH`, `StartupManifest::parse`, `presigned_get` each (900 s).
/// 6. `remote_shell().run(instance, endpoint, start_command(..), MachineStart as JSON)`.
/// 7. `transition(.., Starting, Active, now)`, last. `false` is no error.
///
/// A claim followed by a failure in 4 to 6 gives the slot back
/// (`transition(.., Starting, Terminated, ..)`), best effort. A `Held` slot is never released.
/// Repeating it on a machine that is set up runs `start.sh` again with a token of the same
/// generation. The token and the password are never logged or returned.
pub struct InitDashSvc<'a, R: InitDashRepos, C: InitDashClients> {
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    clients: &'a C,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: InitDashPayload,
    #[allow(dead_code)]
    now: Timestamp,
}

impl<'a, R: InitDashRepos, C: InitDashClients> InitDashSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: InitDashPayload,
        now: Timestamp,
    ) -> Self {
        Self {
            repos,
            clients,
            ctx,
            payload,
            now,
        }
    }
}

impl<R: InitDashRepos, C: InitDashClients> UsecaseAPI<InitDashResponse> for InitDashSvc<'_, R, C> {
    async fn exec(&self) -> Result<InitDashResponse, DomainError> {
        todo!("dash init: endpoint, slot, token, files, ssh, active")
    }
}

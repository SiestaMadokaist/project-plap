use domain::{
    commands::ssh::SshTarget,
    ctx::Context,
    errors::DomainError,
    worker::{Worker, WorkerInstanceId},
};
use dto::resources::ssh::{InitSshPayload, InitSshResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::container::{
        HasDashBootstrap, HasModelStorage, HasRemoteShell, HasSshKeys, HasWorkerTokenIssuer,
    },
    repository::container::{HasUser, HasWorker},
    usecase::UsecaseAPI,
};

trait_repos!(InitSshRepos, HasUser, HasWorker);
trait_clients!(
    InitSshClients,
    HasSshKeys,
    HasRemoteShell,
    HasDashBootstrap,
    HasModelStorage,
    HasWorkerTokenIssuer
);

/// `POST /hq/compute/ssh/init`: turns a machine rented by hand, anywhere, into a worker, with a
/// login the owner gives. Dash's `InitDashSvc` is the same set up, and differs in where the
/// login comes from (dash's own API there, the request here) and in what happens to a slot that
/// is already held (see 4). **Not on dash's route, and not in dash's pool of slots.**
///
/// # What it does, in this order (the order is the design)
///
/// 1. The owner only, as dash's. `ssh_instance_id(provider, ip, port)`, then
///    `SshTarget::assert_public`: nothing else in the request is looked at before both pass.
/// 2. The login. `InitSshLogin::Key { username }` reads `ssh_keys().key(provider)` (`NotFound`
///    becomes `Prerequisite` saying which provider has no key and where it goes);
///    `Password` is used as given. Nothing is written yet.
/// 3. `init_slot(worker().list_by_platform(Ssh), Ssh, instance)`. `None` is `Conflict` (every
///    slot is another machine's). `Free` is `worker().claim_slot`.
/// 4. `Held` is **renewed**: `worker().renew(id, generation, now)`, then the slot is read again.
///    So every init gives the machine a full `maximum_lifetime` from now, whatever is left of
///    the last one, and a slot whose lifetime ran out but that the reaper has not freed yet is
///    carried on, not refused. `false` is `Conflict` (it was freed or claimed under us: ask
///    again). Dash is the opposite on purpose: a retry there gets what is left, so a
///    retry can't make a machine live longer than its platform would let it.
/// 5. `token_lifetime`, then `worker_token_issuer().issue(..)` for the slot's generation. An old
///    token of the same generation stays good until its own expiry.
/// 6. The files: `MANIFEST_PATH`, `StartupManifest::parse`, `presigned_get` each (900 s).
/// 7. `remote_shell().run_as(target, start_command(..), MachineStart as JSON)`.
/// 8. `transition(.., Starting, Active, now)`, last. `false` is no error (a held slot is
///    `Active` already).
///
/// # Failure policy
///
/// A claim followed by a failure in 5 to 7 gives the slot back (`Starting` to `Terminated`),
/// best effort. A `Held` slot is never released, and **is not given its old lifetime back**: a
/// failed init of a renewed slot leaves it renewed, which is harmless (the reaper still ends it
/// at the new time, and tells the owner).
///
/// # Effects on the machine
///
/// `start.sh` runs again, with the new token, and restarts the worker: **a job in flight is
/// lost** (the queue hands it out again). Needs `start_command` to be safe to repeat (todos).
///
/// # What it can't do
///
/// Nothing reaches the machine but this ssh command. It is never stopped by us: the slot
/// ending says the worker is gone, and the owner destroys the machine where it was rented.
/// The password and the key are never logged or returned, and a failed login says only that
/// the machine refused it.
pub struct InitSshSvc<'a, R: InitSshRepos, C: InitSshClients> {
    #[allow(dead_code)] // skeleton: `exec` reads them
    repos: &'a R,
    #[allow(dead_code)]
    clients: &'a C,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: InitSshPayload,
    #[allow(dead_code)]
    now: Timestamp,
}

impl<'a, R: InitSshRepos, C: InitSshClients> InitSshSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: InitSshPayload,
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

// skeleton: the steps `exec` is made of, unused until it is
#[allow(dead_code)]
impl<R: InitSshRepos, C: InitSshClients> InitSshSvc<'_, R, C> {
    /// Same check as dash's (`user().get(..).is_owner`). Two copies for now: when this is
    /// implemented, one of them goes to a shared function.
    async fn assert_owner(&self) -> Result<(), DomainError> {
        todo!("ssh: InitSshSvc::assert_owner: only the owner can set a machine up")
    }

    /// Steps 2: the payload's login as the one `RemoteShell` takes, reading the key if it needs one.
    async fn target(&self) -> Result<SshTarget, DomainError> {
        todo!("ssh: InitSshSvc::target: InitSshLogin to SshLogin, the key from ssh_keys() for Key")
    }

    /// Steps 3 and 4: the slot the machine is in, and whether it was claimed here (a claimed
    /// one is given back on failure; a held one never).
    async fn slot(&self, _instance: &WorkerInstanceId) -> Result<(Worker, bool), DomainError> {
        todo!("ssh: InitSshSvc::slot: init_slot over Platform::Ssh, claim_slot for Free, renew then get for Held")
    }

    /// Steps 5 to 7: the token, the files, and the machine started with them. The time its
    /// token stops working.
    async fn start(&self, _slot: &Worker, _target: &SshTarget) -> Result<Timestamp, DomainError> {
        todo!("ssh: InitSshSvc::start: token_lifetime, issue, manifest + presigned urls, run_as(start_command)")
    }

    /// Gives a claim back. Best effort, as dash's.
    async fn release(&self, _slot: &Worker) {
        todo!("ssh: InitSshSvc::release: transition Starting to Terminated, log a failure")
    }
}

impl<R: InitSshRepos, C: InitSshClients> UsecaseAPI<InitSshResponse> for InitSshSvc<'_, R, C> {
    async fn exec(&self) -> Result<InitSshResponse, DomainError> {
        todo!("ssh: InitSshSvc::exec: steps 1 to 8 of the type's doc, in order")
    }
}

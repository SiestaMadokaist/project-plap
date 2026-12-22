use std::time::Duration;

use domain::{
    commands::ssh::{ssh_instance_id, SshLogin, SshTarget},
    ctx::Context,
    errors::DomainError,
    storage::StoragePath,
    worker::{
        startup::{
            init_slot, start_command, token_lifetime, InitSlot, MachineStart, StartupFile,
            StartupManifest, MANIFEST_PATH,
        },
        Platform, Worker, WorkerInstanceId, WorkerStatus,
    },
};
use dto::resources::ssh::{InitSshLogin, InitSshPayload, InitSshResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use super::assert_owner;
use crate::application::ports::{
    clients::{
        container::{
            HasDashBootstrap, HasModelStorage, HasRemoteShell, HasSshKeys, HasWorkerTokenIssuer,
        },
        remote_shell::RemoteShell,
        ssh_keys::SshKeys,
        storage::StorageClient,
        worker_token::WorkerTokenIssuer,
    },
    repository::{
        container::{HasUser, HasWorker},
        error::RepositoryError,
        worker::{WorkerError, WorkerRepository},
    },
    usecase::UsecaseAPI,
};

/// How long the presigned urls of the files last: the machine downloads them at once.
const FILE_URL_TTL: Duration = Duration::from_secs(900);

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
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: InitSshPayload,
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

impl<R: InitSshRepos, C: InitSshClients> InitSshSvc<'_, R, C> {
    /// Steps 2: the payload's login as the one `RemoteShell` takes, reading the key if it needs one.
    async fn target(&self) -> Result<SshTarget, DomainError> {
        let login = match &self.payload.login {
            InitSshLogin::Password { username, password } => SshLogin::Password {
                username: username.clone(),
                password: password.clone(),
            },
            InitSshLogin::Key { username } => {
                let provider = &self.payload.provider;
                let privkey = self
                    .clients
                    .ssh_keys()
                    .key(provider)
                    .await
                    .map_err(|e| match e {
                        DomainError::NotFound => DomainError::Prerequisite(format!(
                            "no ssh key for {provider}: upload it to worker/sshkey/{provider}"
                        )),
                        e => e,
                    })?;
                SshLogin::Key {
                    username: username.clone(),
                    privkey,
                }
            }
        };
        Ok(SshTarget {
            ip: self.payload.ip,
            port: self.payload.port,
            login,
            host_key: self.payload.host_key.clone(),
        })
    }

    /// Refuses an address that is not public, before the login is looked at.
    fn assert_public(&self) -> Result<(), DomainError> {
        // the check is the target's, and only reads the address: no login yet
        SshTarget {
            ip: self.payload.ip,
            port: self.payload.port,
            login: SshLogin::Password {
                username: String::new(),
                password: String::new(),
            },
            host_key: None,
        }
        .assert_public()
    }

    /// Steps 3 and 4: the slot the machine is in, and whether it was claimed here (a claimed
    /// one is given back on failure; a held one never).
    async fn slot(&self, instance: &WorkerInstanceId) -> Result<(Worker, bool), DomainError> {
        let workers = self.repos.worker();
        let slots = workers.list_by_platform(Platform::Ssh).await?;
        match init_slot(&slots, Platform::Ssh, instance) {
            None => Err(conflict("every ssh slot is in use".into())),
            Some(InitSlot::Free(id)) => {
                let slot = workers.claim_slot(&id, instance, self.now).await?;
                Ok((slot, true))
            }
            Some(InitSlot::Held(id)) => {
                let changed = || conflict(format!("{id} changed while being set up: try again"));
                let held = slots.iter().find(|w| w.id == id).ok_or_else(changed)?;
                if !workers.renew(&id, held.generation, self.now).await? {
                    return Err(changed());
                }
                Ok((workers.get(&id).await?, false))
            }
        }
    }

    /// Steps 5 to 7: the token, the files, and the machine started with them. The time its
    /// token stops working.
    async fn start(&self, slot: &Worker, target: &SshTarget) -> Result<Timestamp, DomainError> {
        let lifetime = token_lifetime(slot, self.now).ok_or_else(|| {
            DomainError::Prerequisite(format!("{} has no lifetime left", slot.id))
        })?;
        let token =
            self.clients
                .worker_token_issuer()
                .issue(&slot.id, slot.generation, lifetime)?;
        let storage = self.clients.model_storage();
        let text = storage.read(&StoragePath(MANIFEST_PATH.into())).await?;
        let manifest = StartupManifest::parse(&text)?;
        let mut files = Vec::with_capacity(manifest.files.len());
        for entry in manifest.files {
            let url = storage
                .presigned_get(&StoragePath(entry.key), FILE_URL_TTL)
                .await?;
            files.push(StartupFile {
                path: entry.path,
                url,
                sha256: entry.sha256,
            });
        }
        let expires_at = Timestamp(self.now.0.saturating_add(lifetime.0));
        let input = serde_json::to_vec(&MachineStart {
            token,
            expires_at,
            files,
        })?;
        let command = start_command(self.clients.dash_bootstrap(), self.payload.profile);
        self.clients
            .remote_shell()
            .run_as(target, &command, &input)
            .await?;
        Ok(expires_at)
    }

    /// Gives a claim back. Best effort, as dash's.
    async fn release(&self, slot: &Worker) {
        let released = self
            .repos
            .worker()
            .transition(
                &slot.id,
                slot.generation,
                WorkerStatus::Starting,
                WorkerStatus::Terminated,
                self.now,
            )
            .await;
        if let Err(e) = released {
            tracing::warn!("ssh init: could not give {} back: {e}", slot.id);
        }
    }
}

fn conflict(message: String) -> DomainError {
    let error: WorkerError = RepositoryError::Conflict(message);
    error.into()
}

impl<R: InitSshRepos, C: InitSshClients> UsecaseAPI<InitSshResponse> for InitSshSvc<'_, R, C> {
    async fn exec(&self) -> Result<InitSshResponse, DomainError> {
        assert_owner(self.repos, self.ctx).await?;
        let instance = ssh_instance_id(&self.payload.provider, self.payload.ip, self.payload.port)?;
        self.assert_public()?;
        // before anything is written: a missing key takes no slot
        let target = self.target().await?;
        let (slot, claimed) = self.slot(&instance).await?;
        let expires_at = match self.start(&slot, &target).await {
            Ok(expires_at) => expires_at,
            Err(e) => {
                if claimed {
                    self.release(&slot).await;
                }
                return Err(e);
            }
        };
        // `false` is no error: a held slot is `Active` already
        self.repos
            .worker()
            .transition(
                &slot.id,
                slot.generation,
                WorkerStatus::Starting,
                WorkerStatus::Active,
                self.now,
            )
            .await?;
        Ok(InitSshResponse {
            worker: slot.id,
            expires_at,
        })
    }
}

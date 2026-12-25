use std::time::Duration;

use domain::{
    commands::ssh::SshTarget,
    ctx::Context,
    errors::DomainError,
    storage::StoragePath,
    worker::{
        startup::{
            is_plain_instance_id, pick_slot, start_command, token_lifetime, InitSlot, MachineStart,
            StartupFile, StartupManifest, MANIFEST_PATH,
        },
        Worker, WorkerStatus,
    },
};
use dto::resources::workers::{InitWorkerPayload, WorkerLeaseResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use super::{assert_owner, conflict, external_target};
use crate::application::ports::{
    clients::container::{
        HasDash, HasDashBootstrap, HasModelStorage, HasRemoteShell, HasSshKeys,
        HasWorkerTokenIssuer,
    },
    clients::{remote_shell::RemoteShell, storage::StorageClient, worker_token::WorkerTokenIssuer},
    repository::container::{HasUser, HasWorker},
    repository::worker::WorkerRepository,
    usecase::UsecaseAPI,
};

/// How long the presigned urls of the files last: the machine downloads them at once.
const FILE_URL_TTL: Duration = Duration::from_secs(900);

trait_repos!(InitWorkerRepos, HasUser, HasWorker);
trait_clients!(
    InitWorkerClients,
    HasDash,
    HasSshKeys,
    HasRemoteShell,
    HasDashBootstrap,
    HasModelStorage,
    HasWorkerTokenIssuer
);

/// `POST /hq/workers/init`: the owner only. In order:
///
/// 1. `is_plain_instance_id`; `login_source`, and `assert_public_address` for a given one.
/// 2. The login (`ssh_target`, or `dash().ssh_endpoint`; still booting is `Prerequisite`).
///    Nothing is written before this.
/// 3. `pick_slot(list(), profile.engine(), ..)`: another engine's is `Prerequisite("reset it")`,
///    `None` is `Conflict` (the quota). A free one is claimed.
/// 4. A token for what is left of the lifetime (nothing left is `Prerequisite("renew it")`),
///    the files, and `start_command` over ssh.
/// 5. `Starting` to `Active`.
///
/// A slot claimed here is given back on a later failure; a held one never is. A repeat never
/// extends a lifetime: that is renew's.
///
/// Not guarded: two inits of one machine at the same moment can each claim a free slot of the
/// engine (the same as the dash and ssh inits). `reset` frees the extra one.
pub struct InitWorkerSvc<'a, R: InitWorkerRepos, C: InitWorkerClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: InitWorkerPayload,
    now: Timestamp,
}

impl<'a, R: InitWorkerRepos, C: InitWorkerClients> InitWorkerSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: InitWorkerPayload,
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

impl<R: InitWorkerRepos, C: InitWorkerClients> InitWorkerSvc<'_, R, C> {
    /// The token, the files, and the machine started with them. The time the token stops working.
    async fn start(&self, worker: &Worker, target: &SshTarget) -> Result<Timestamp, DomainError> {
        let lifetime = token_lifetime(worker, self.now).ok_or_else(|| {
            DomainError::Prerequisite(format!("{} has no lifetime left: renew it", worker.id))
        })?;
        let token =
            self.clients
                .worker_token_issuer()
                .issue(&worker.id, worker.generation, lifetime)?;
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

    /// Gives a claim back, best effort.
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
            tracing::warn!("worker init: could not give {} back: {e}", slot.id);
        }
    }
}

impl<R: InitWorkerRepos, C: InitWorkerClients> UsecaseAPI<WorkerLeaseResponse>
    for InitWorkerSvc<'_, R, C>
{
    async fn exec(&self) -> Result<WorkerLeaseResponse, DomainError> {
        assert_owner(self.repos, self.ctx).await?;
        let InitWorkerPayload {
            profile,
            vendor,
            instance_id: instance,
            ssh,
        } = &self.payload;
        if !is_plain_instance_id(instance) {
            return Err(DomainError::ValidationError("not an instance id".into()));
        }
        // before anything is written: a machine that can't be reached takes no slot
        let target = external_target(
            self.clients.ssh_keys(),
            self.clients.dash(),
            vendor,
            instance,
            ssh.as_ref(),
        )
        .await?;

        let slots = self.repos.worker();
        let rows = slots.list().await?;
        let engine = profile.engine();
        let picked = pick_slot(&rows, engine, vendor, instance).map_err(|id| {
            DomainError::Prerequisite(format!(
                "{id} holds this machine for another engine: reset it first"
            ))
        })?;
        let (slot, claimed) = match picked {
            None => return Err(conflict("every slot of this engine is in use".into())),
            Some(InitSlot::Free(id)) => (
                slots.claim_slot(&id, vendor, instance, self.now).await?,
                true,
            ),
            Some(InitSlot::Held(id)) => {
                let held = rows.into_iter().find(|w| w.id == id);
                let held = held.ok_or_else(|| conflict(format!("{id} is gone: try again")))?;
                (held, false)
            }
        };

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
        slots
            .transition(
                &slot.id,
                slot.generation,
                WorkerStatus::Starting,
                WorkerStatus::Active,
                self.now,
            )
            .await?;
        Ok(WorkerLeaseResponse {
            engine,
            expires_at,
            inactivity_tolerance: slot.inactivity_tolerance(),
            worker: slot.id,
        })
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        commands::ssh::SshProvider,
        user::{Role, User},
        worker::{startup::DashProfile, Engine, WorkerInstanceId},
    };
    use dto::resources::workers::{InitSshLogin, SshAccess};
    use pkg::{
        auth::claims::{AuthClaims, Username, WorkerId},
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, unit::Generation},
    };

    use super::*;
    use crate::application::ports::{
        clients::{
            dash::MockDashClient, remote_shell::MockRemoteShell, ssh_keys::MockSshKeys,
            storage::MockStorageClient, worker_token::MockWorkerTokenIssuer,
        },
        repository::{user::MockUserRepository, worker::MockWorkerRepository},
    };

    const NOW: Timestamp = Timestamp(100_000);

    struct Repos(MockUserRepository, MockWorkerRepository);
    impl HasUser for Repos {
        type User = MockUserRepository;
        fn user(&self) -> &Self::User {
            &self.0
        }
    }
    impl HasWorker for Repos {
        type Worker = MockWorkerRepository;
        fn worker(&self) -> &Self::Worker {
            &self.1
        }
    }

    struct Clients {
        dash: MockDashClient,
        keys: MockSshKeys,
        shell: MockRemoteShell,
        bootstrap: domain::worker::startup::DashBootstrap,
        storage: MockStorageClient,
        issuer: MockWorkerTokenIssuer,
    }
    impl HasDash for Clients {
        type Dash = MockDashClient;
        fn dash(&self) -> &Self::Dash {
            &self.dash
        }
    }
    impl HasSshKeys for Clients {
        type Keys = MockSshKeys;
        fn ssh_keys(&self) -> &Self::Keys {
            &self.keys
        }
    }
    impl HasRemoteShell for Clients {
        type Shell = MockRemoteShell;
        fn remote_shell(&self) -> &Self::Shell {
            &self.shell
        }
    }
    impl HasDashBootstrap for Clients {
        fn dash_bootstrap(&self) -> &domain::worker::startup::DashBootstrap {
            &self.bootstrap
        }
    }
    impl HasModelStorage for Clients {
        type ModelStorage = MockStorageClient;
        fn model_storage(&self) -> &Self::ModelStorage {
            &self.storage
        }
    }
    impl HasWorkerTokenIssuer for Clients {
        type Issuer = MockWorkerTokenIssuer;
        fn worker_token_issuer(&self) -> &Self::Issuer {
            &self.issuer
        }
    }

    /// no expectation set: a call to anything panics
    fn clients() -> Clients {
        Clients {
            dash: MockDashClient::new(),
            keys: MockSshKeys::new(),
            shell: MockRemoteShell::new(),
            bootstrap: domain::worker::startup::DashBootstrap {
                start_sh_url: pkg::types::strings::URL("https://example.com/start.sh".into()),
                api_base: pkg::types::strings::URL("https://example.com".into()),
                ws_url: None,
            },
            storage: MockStorageClient::new(),
            issuer: MockWorkerTokenIssuer::new(),
        }
    }

    fn row(engine: Engine, held: bool) -> Worker {
        Worker {
            id: WorkerId("slot-1".into()),
            engine,
            status: if held {
                WorkerStatus::Active
            } else {
                WorkerStatus::Terminated
            },
            generation: Generation(3),
            status_since: NOW,
            spawned_at: NOW,
            last_activity: None,
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            vendor: held.then(|| SshProvider("rackloom".into())),
            instance_id: held.then(|| WorkerInstanceId("box".into())),
        }
    }

    async fn exec(
        slots: MockWorkerRepository,
        clients: &Clients,
    ) -> Result<WorkerLeaseResponse, DomainError> {
        let mut users = MockUserRepository::new();
        users.expect_get().returning(|_| {
            Ok(User {
                username: Username("alice".into()),
                activated_at: None,
                address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
                created_at: Timestamp(1),
                last_login: None,
                role: Role::Creator,
                models: vec![],
                attribution_ttl: None,
                is_owner: true,
            })
        });
        let repos = Repos(users, slots);
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        let ctx = Context::new(
            claims,
            TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4()),
        );
        let payload = InitWorkerPayload {
            profile: DashProfile::Anima4090,
            vendor: SshProvider("rackloom".into()),
            instance_id: WorkerInstanceId("box".into()),
            ssh: Some(SshAccess {
                ip: "8.8.8.8".parse().unwrap(),
                port: 22,
                login: InitSshLogin::Password {
                    username: "root".into(),
                    password: "p".into(),
                },
                host_key: None,
            }),
        };
        InitWorkerSvc::new(&repos, clients, &ctx, payload, NOW)
            .exec()
            .await
    }

    #[tokio::test]
    async fn a_claimed_slot_is_given_back_when_the_set_up_fails() {
        let mut slots = MockWorkerRepository::new();
        slots
            .expect_list()
            .returning(|| Ok(vec![row(Engine::Rtx4090, false)]));
        slots
            .expect_claim_slot()
            .once()
            .returning(|_, _, _, _| Ok(row(Engine::Rtx4090, false)));
        slots
            .expect_transition()
            .withf(|_, _, from, to, _| {
                *from == WorkerStatus::Starting && *to == WorkerStatus::Terminated
            })
            .once()
            .returning(|_, _, _, _, _| Ok(true));
        let mut clients = clients();
        clients
            .issuer
            .expect_issue()
            .returning(|_, _, _| Err(DomainError::Disconnected("no".into())));
        assert!(exec(slots, &clients).await.is_err());
    }

    #[tokio::test]
    async fn a_held_slot_is_never_given_back() {
        let mut slots = MockWorkerRepository::new();
        slots
            .expect_list()
            .returning(|| Ok(vec![row(Engine::Rtx4090, true)]));
        let mut clients = clients();
        clients
            .issuer
            .expect_issue()
            .returning(|_, _, _| Err(DomainError::Disconnected("no".into())));
        assert!(exec(slots, &clients).await.is_err());
    }

    #[tokio::test]
    async fn another_engines_slot_and_a_full_quota_write_nothing() {
        let mut held = MockWorkerRepository::new();
        held.expect_list()
            .returning(|| Ok(vec![row(Engine::B6000, true)]));
        let result = exec(held, &clients()).await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));

        let mut full = MockWorkerRepository::new();
        full.expect_list().returning(|| Ok(vec![]));
        assert!(exec(full, &clients()).await.is_err());
    }
}

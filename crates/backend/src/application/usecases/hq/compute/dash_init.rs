use std::time::Duration;

use domain::{
    commands::dash::DashSshEndpoint,
    ctx::Context,
    errors::DomainError,
    storage::StoragePath,
    worker::{
        startup::{
            init_slot, is_plain_instance_id, start_command, token_lifetime, InitSlot, MachineStart,
            StartupFile, StartupManifest, MANIFEST_PATH,
        },
        Platform, Worker, WorkerInstanceId, WorkerStatus,
    },
};
use dto::resources::dash::{InitDashPayload, InitDashResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::{
        container::{
            HasDash, HasDashBootstrap, HasModelStorage, HasRemoteShell, HasWorkerTokenIssuer,
        },
        dash::DashClient,
        remote_shell::RemoteShell,
        storage::StorageClient,
        worker_token::WorkerTokenIssuer,
    },
    repository::{
        container::{HasUser, HasWorker},
        user::UserRepository,
        worker::WorkerRepository,
    },
    usecase::UsecaseAPI,
};

/// How long the presigned urls of the files last: the machine downloads them at once.
const FILE_URL_TTL: Duration = Duration::from_secs(900);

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
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: InitDashPayload,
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

impl<R: InitDashRepos, C: InitDashClients> InitDashSvc<'_, R, C> {
    async fn assert_owner(&self) -> Result<(), DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        if !self.repos.user().get(&auth.username).await?.is_owner {
            return Err(DomainError::NotAllowed(
                "only the owner can set a machine up".into(),
            ));
        }
        Ok(())
    }

    /// the slot the machine is set up in, and whether it was claimed here
    async fn slot(&self, instance: &WorkerInstanceId) -> Result<(Worker, bool), DomainError> {
        let slots = self.repos.worker().list_by_platform(Platform::Dash).await?;
        match init_slot(&slots, Platform::Dash, instance) {
            None => Err(DomainError::Prerequisite(
                "every dash slot is in use".into(),
            )),
            Some(InitSlot::Held(id)) => Ok((self.repos.worker().get(&id).await?, false)),
            Some(InitSlot::Free(id)) => {
                let slot = self
                    .repos
                    .worker()
                    .claim_slot(&id, instance, self.now)
                    .await?;
                Ok((slot, true))
            }
        }
    }

    /// Steps 4 to 6: the token, the files, and the machine started with them.
    async fn start(
        &self,
        slot: &Worker,
        endpoint: &DashSshEndpoint,
    ) -> Result<Timestamp, DomainError> {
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
            .run(&self.payload.instance_id, endpoint, &command, &input)
            .await?;
        Ok(expires_at)
    }

    /// Gives a claim back. Best effort: if this write fails too, the reaper sets the slot right.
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
            tracing::warn!("dash init: could not give {} back: {e}", slot.id);
        }
    }
}

impl<R: InitDashRepos, C: InitDashClients> UsecaseAPI<InitDashResponse> for InitDashSvc<'_, R, C> {
    async fn exec(&self) -> Result<InitDashResponse, DomainError> {
        self.assert_owner().await?;
        let instance = WorkerInstanceId(self.payload.instance_id.0.clone());
        if !is_plain_instance_id(&instance) {
            return Err(DomainError::ValidationError("not an instance id".into()));
        }
        // before anything is written: a booting machine is asked for again later
        let endpoint = self
            .clients
            .dash()
            .ssh_endpoint(&self.payload.instance_id)
            .await?;
        if !endpoint.is_reachable() {
            return Err(DomainError::Prerequisite("still booting".into()));
        }
        let (slot, claimed) = self.slot(&instance).await?;
        let expires_at = match self.start(&slot, &endpoint).await {
            Ok(expires_at) => expires_at,
            Err(e) => {
                if claimed {
                    self.release(&slot).await;
                }
                return Err(e);
            }
        };
        // `false` is no error: the reaper, or an earlier call, got there first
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
        Ok(InitDashResponse {
            worker: slot.id,
            expires_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        commands::dash::DashInstanceId,
        user::{Role, User},
        worker::startup::{DashBootstrap, DashProfile},
    };
    use pkg::{
        auth::claims::{AuthClaims, Username, WorkerId, JWT},
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, strings::URL, unit::Generation},
    };

    use super::*;
    use crate::application::ports::{
        clients::{
            dash::MockDashClient, remote_shell::MockRemoteShell, storage::MockStorageClient,
            worker_token::MockWorkerTokenIssuer,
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
        shell: MockRemoteShell,
        storage: MockStorageClient,
        issuer: MockWorkerTokenIssuer,
        bootstrap: DashBootstrap,
    }

    impl HasDash for Clients {
        type Dash = MockDashClient;
        fn dash(&self) -> &Self::Dash {
            &self.dash
        }
    }

    impl HasRemoteShell for Clients {
        type Shell = MockRemoteShell;
        fn remote_shell(&self) -> &Self::Shell {
            &self.shell
        }
    }

    impl HasDashBootstrap for Clients {
        fn dash_bootstrap(&self) -> &DashBootstrap {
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

    fn users(is_owner: bool) -> MockUserRepository {
        let mut repo = MockUserRepository::new();
        repo.expect_get().returning(move |_| {
            Ok(User {
                username: Username("alice".into()),
                activated_at: None,
                address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
                created_at: Timestamp(1),
                last_login: None,
                role: Role::Creator,
                models: vec![],
                attribution_ttl: None,
                is_owner,
            })
        });
        repo
    }

    fn slot(status: WorkerStatus, instance: Option<&str>) -> Worker {
        Worker {
            id: WorkerId("dash1".into()),
            platform: Platform::Dash,
            status,
            generation: Generation(5),
            status_since: NOW,
            spawned_at: NOW,
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            last_activity: None,
            instance_id: instance.map(|i| WorkerInstanceId(i.into())),
        }
    }

    /// no expectation set: a call to anything panics
    fn clients() -> Clients {
        Clients {
            dash: MockDashClient::new(),
            shell: MockRemoteShell::new(),
            storage: MockStorageClient::new(),
            issuer: MockWorkerTokenIssuer::new(),
            bootstrap: DashBootstrap {
                start_sh_url: URL("https://files.test/start.sh".into()),
                api_base: URL("https://api.test".into()),
                ws_url: None,
            },
        }
    }

    fn endpoint(clients: &mut Clients, reason: Option<&'static str>) {
        clients.dash.expect_ssh_endpoint().returning(move |_| {
            Ok(DashSshEndpoint {
                ip: "203.0.113.7".parse().unwrap(),
                port: 2222,
                username: "ubuntu".into(),
                password: "p".into(),
                unreachable_reason: reason.map(Into::into),
            })
        });
    }

    /// a reachable machine whose token and files can be made
    fn ready() -> Clients {
        let mut c = clients();
        endpoint(&mut c, None);
        c.issuer
            .expect_issue()
            .returning(|_, _, _| Ok(JWT("token".into())));
        c.storage
            .expect_read()
            .returning(|_| Ok(r#"{"files":[{"path":"lib.sh","key":"setup/lib.sh"}]}"#.into()));
        c.storage
            .expect_presigned_get()
            .returning(|p, _| Ok(format!("https://signed/{}", p.0)));
        c
    }

    fn transition(repo: &mut MockWorkerRepository, to: WorkerStatus) {
        repo.expect_transition()
            .once()
            .withf(move |_, g, from, t, _| g.0 == 5 && *from == WorkerStatus::Starting && *t == to)
            .returning(|_, _, _, _, _| Ok(true));
    }

    /// one free slot, claimed
    fn free() -> MockWorkerRepository {
        let mut repo = MockWorkerRepository::new();
        repo.expect_list_by_platform()
            .returning(|_| Ok(vec![slot(WorkerStatus::Terminated, None)]));
        repo.expect_claim_slot()
            .once()
            .withf(|id, i, _| id.0 == "dash1" && i.0 == "i-a")
            .returning(|_, _, _| Ok(slot(WorkerStatus::Starting, Some("i-a"))));
        repo
    }

    async fn exec(
        is_owner: bool,
        worker: MockWorkerRepository,
        clients: &Clients,
    ) -> Result<InitDashResponse, DomainError> {
        let repos = Repos(users(is_owner), worker);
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
        let payload = InitDashPayload {
            instance_id: DashInstanceId("i-a".into()),
            profile: DashProfile::H3Rtx6000,
        };
        InitDashSvc::new(&repos, clients, &ctx, payload, NOW)
            .exec()
            .await
    }

    #[tokio::test]
    async fn a_free_slot_is_claimed_the_machine_started_and_the_slot_marked_active() {
        let mut c = ready();
        c.shell
            .expect_run()
            .once()
            .withf(|_, host, command, input| {
                let start: MachineStart = serde_json::from_slice(input).unwrap();
                host.port == 2222
                    && command.contains("nohup bash start.sh 'h3-rtx6000'")
                    && !command.contains("token")
                    && start.token.0 == "token"
                    && start.files[0].url == "https://signed/setup/lib.sh"
            })
            .returning(|_, _, _, _| Ok(()));
        let mut repo = free();
        transition(&mut repo, WorkerStatus::Active);
        let done = exec(true, repo, &c).await.unwrap();
        assert_eq!(done.worker.0, "dash1");
        assert_eq!(done.expires_at.0, NOW.0 + 10_800);
    }

    #[tokio::test]
    async fn only_the_owner_may() {
        let result = exec(false, MockWorkerRepository::new(), &clients()).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn a_booting_machine_takes_no_slot() {
        let mut c = clients();
        endpoint(&mut c, Some("instance is starting"));
        let result = exec(true, MockWorkerRepository::new(), &c).await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }

    #[tokio::test]
    async fn a_claim_is_given_back_when_the_machine_could_not_be_started() {
        let mut c = ready();
        c.shell
            .expect_run()
            .returning(|_, _, _, _| Err(DomainError::Disconnected("ssh".into())));
        let mut repo = free();
        transition(&mut repo, WorkerStatus::Terminated);
        let result = exec(true, repo, &c).await;
        assert!(matches!(result, Err(DomainError::Disconnected(_))));
    }

    #[tokio::test]
    async fn a_slot_the_machine_already_holds_is_never_released() {
        let mut c = ready();
        c.shell
            .expect_run()
            .returning(|_, _, _, _| Err(DomainError::Disconnected("ssh".into())));
        let mut repo = MockWorkerRepository::new();
        repo.expect_list_by_platform()
            .returning(|_| Ok(vec![slot(WorkerStatus::Active, Some("i-a"))]));
        repo.expect_get()
            .returning(|_| Ok(slot(WorkerStatus::Active, Some("i-a"))));
        assert!(exec(true, repo, &c).await.is_err());
    }
}

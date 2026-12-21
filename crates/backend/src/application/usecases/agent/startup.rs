use std::time::Duration;

use domain::{
    errors::DomainError,
    storage::StoragePath,
    user::Role,
    worker::{
        startup::{
            is_plain_instance_id, startup_step, ticket_is_fresh, token_lifetime, StartupManifest,
            StartupStep, MANIFEST_PATH,
        },
        Platform, WorkerStatus,
    },
};
use dto::resources::startup::{StartupFile, StartupPayload, StartupResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::{
        container::{HasModelStorage, HasStartupTicketVerifier, HasWorkerTokenIssuer},
        startup::StartupTicketVerifier,
        storage::StorageClient,
        worker_token::WorkerTokenIssuer,
    },
    repository::{
        container::{HasUser, HasWorker},
        error::RepositoryError,
        user::UserRepository,
        worker::WorkerRepository,
    },
    usecase::UsecaseAPI,
};

/// How long the presigned urls of the files last. The machine downloads them at once, so this is
/// for a slow link and one retry, not for keeping.
const FILE_URL_TTL: Duration = Duration::from_secs(900);

trait_repos!(StartupRepos, HasUser, HasWorker);
trait_clients!(
    StartupClients,
    HasStartupTicketVerifier,
    HasWorkerTokenIssuer,
    HasModelStorage
);

/// A dash machine asks for its token and its files (`POST /agents/external/startup`, a **public**
/// route: the caller has no session, its credential is the signed ticket in the body).
///
/// The ticket is `{name, instance_id, iat, signature}`, made on the owner's own machine by
/// `./startup <slot> <instance id>` and handed to the dash machine over ssh. Dash takes no startup
/// script and no custom image, and its machine must never hold a wallet key: so it holds a ticket
/// for a minute, and a token after.
///
/// The ticket names the **slot** and the **machine** it is for (both signed). The slot is written
/// with the machine's instance id when claimed, and gives its token again only to that machine.
/// One slot per call is what makes two calls at once safe: they meet on one row.
///
/// # What it does, in this order (the order is the design)
///
/// 1. **Fresh and plain.** `ticket_is_fresh(iat, now)` and `is_plain_instance_id`. Cheap, and
///    first: a stale ticket costs nothing more.
/// 2. **Who signed.** `startup_ticket_verifier().signer(name, instance_id, iat, signature)`, then
///    `user().find(address)`, and the user must be a `Creator`. (Same bar as `/hq/compute/*`: it
///    starts something that costs money.) A wallet that is not a user is the same refusal as a
///    wrong signature.
/// 3. **The slot.** `worker().get(name)`, then `startup_step(&slot, &others, instance_id)` (the
///    other dash slots are listed only for a free slot, to refuse a second slot for one machine):
///    - `Claim`: `worker().claim_slot(name, instance_id, now)`. `Conflict` is lost a race: refused.
///    - `Reissue`: the slot is held by this machine, at its generation. Nothing is written yet.
///      This is what makes the call safe to repeat: a failed ssh, or a lost response, is fixed by
///      running `./startup` again, with no respawn and no stuck slot.
/// 4. **The token.** `token_lifetime(&slot, now)` (`None` is refused: the machine's time is up),
///    then `worker_token_issuer().issue(name, generation, lifetime)` for the generation the claim
///    gave, or the row's for a reissue.
/// 5. **The files.** Read `MANIFEST_PATH` from the model storage, parse a `StartupManifest`
///    (a `path` that is absolute or has `..` is refused), and `presigned_get` each `key`. A manifest that is
///    missing or unreadable fails the call: a machine with a token and nothing to run is worse
///    than a retry.
/// 6. **Say it is up.** `transition(name, generation, Starting, Active, now)`, **last**. `false`
///    is no error (the reaper, or an earlier call, got there first). A crash before it leaves
///    `Starting`, and the next call reissues.
///
/// # Failure policy
///
/// - **Every refusal in 1 to 3 is one `NotAllowed` with one message**, whichever check failed, so a
///   caller learns nothing about which names exist or which part was wrong. The detail goes to the
///   log, never to the response. (A public route that mints credentials.)
/// - It **fails closed**: a repository or storage error is an error, never a pass.
/// - A claim followed by a failure in 4 or 5 gives the slot back
///   (`transition(.., Starting, Terminated, ..)`); if that write fails too the reaper heals it
///   (`Starting` with no machine past the grace is `Terminated`).
/// - Replay: a captured ticket works again until `iat` leaves the window, and gives the same
///   slot at the same generation a token the machine already has: no more than it holds.
///   It can't start a different machine (the instance id is signed), and can't be re-dated (`iat` is signed).
/// - Two calls at once for one slot meet on its row (a conditional write): one claims, the other
///   finds it held and is reissued, or loses and is refused.
/// - One machine, one slot: a free slot is refused for a machine that holds another. That list is
///   not a lock (two `./startup` for one machine and two slots at once could still pass it), but
///   the ticket is made by hand, one at a time, and a duplicate would need two of them in a
///   millisecond. If it ever happens the reaper's note in `todos/feats/reaper-backstop-and-dash-arm.md` applies.
///
/// # What it does not do
///
/// It does not launch or find a machine: dash's API is not wired (`DashClient` is `todo!`), and
/// the machine is rented by hand. It trusts the creator who signed that the instance id is a real
/// machine of theirs; the 3 hour token is what ends it unless the owner terminates it (see
/// `todos/feats/dash-startup.md`). The slot names its instance, for the reaper to use later.
///
/// The token is a secret: never logged, never in an error (`StartupResponse` has no `Debug`).
pub struct StartupSvc<'a, R: StartupRepos, C: StartupClients> {
    repos: &'a R,
    clients: &'a C,
    payload: StartupPayload,
    /// the clock, from the caller: the usecase reads none, so a test can set it
    now: Timestamp,
}

impl<'a, R: StartupRepos, C: StartupClients> StartupSvc<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, payload: StartupPayload, now: Timestamp) -> Self {
        Self {
            repos,
            clients,
            payload,
            now,
        }
    }

    /// The one answer to every refusal of steps 1 to 3 (and to a slot with no time left).
    fn refused() -> DomainError {
        DomainError::NotAllowed("startup".into())
    }

    /// Gives a claim back when a later step failed. Best effort: if this write fails too, the
    /// reaper sets the slot right.
    async fn release(&self, claimed: &domain::worker::Worker) {
        let id = &claimed.id;
        match self
            .repos
            .worker()
            .transition(
                id,
                claimed.generation,
                WorkerStatus::Starting,
                WorkerStatus::Terminated,
                self.now,
            )
            .await
        {
            Ok(_) => {}
            Err(e) => tracing::warn!("startup: could not give {id} back after a failure: {e}"),
        }
    }

    /// Steps 4 and 5: what the machine is given. Nothing here writes.
    async fn grant(&self, worker: &domain::worker::Worker) -> Result<StartupResponse, DomainError> {
        let lifetime = token_lifetime(worker, self.now).ok_or_else(|| {
            tracing::info!("startup: {} has no lifetime left", worker.id);
            Self::refused()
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
        Ok(StartupResponse {
            token,
            expires_at: Timestamp(self.now.0.saturating_add(lifetime.0)),
            files,
        })
    }
}

impl<R: StartupRepos, C: StartupClients> UsecaseAPI<StartupResponse> for StartupSvc<'_, R, C> {
    async fn exec(&self) -> Result<StartupResponse, DomainError> {
        let StartupPayload {
            name,
            instance_id,
            iat,
            signature,
        } = &self.payload;

        // 1. fresh and plain
        if !ticket_is_fresh(*iat, self.now) || !is_plain_instance_id(instance_id) {
            tracing::info!("startup: stale ticket, or a bad instance id");
            return Err(Self::refused());
        }

        // 2. who signed, and may they
        let signer = self
            .clients
            .startup_ticket_verifier()
            .signer(name, instance_id, *iat, signature)
            .map_err(|e| {
                tracing::info!("startup: bad signature for {name}: {e}");
                Self::refused()
            })?;
        let user = match self.repos.user().find(&signer).await {
            Ok(user) => user,
            Err(RepositoryError::NotFound(_)) => {
                tracing::info!("startup: {} is not a user", signer.get().s);
                return Err(Self::refused());
            }
            Err(e) => return Err(e.into()),
        };
        if user.role != Role::Creator {
            tracing::info!("startup: {} is not a creator", user.username);
            return Err(Self::refused());
        }

        // 3. the slot
        let worker = match self.repos.worker().get(name).await {
            Ok(worker) => worker,
            Err(RepositoryError::NotFound(_)) => {
                tracing::info!("startup: no slot {name}");
                return Err(Self::refused());
            }
            Err(e) => return Err(e.into()),
        };
        // only a free slot needs the others (to refuse a second slot for one machine)
        let others = if worker.status == WorkerStatus::Terminated {
            self.repos.worker().list_by_platform(Platform::Dash).await?
        } else {
            Vec::new()
        };
        let step = startup_step(&worker, &others, instance_id).inspect_err(|_| {
            tracing::info!("startup: {name} is not for {instance_id}");
        })?;
        let (slot, claimed_now) = match step {
            StartupStep::Claim => {
                match self
                    .repos
                    .worker()
                    .claim_slot(name, instance_id, self.now)
                    .await
                {
                    Ok(slot) => (slot, true),
                    Err(RepositoryError::Conflict(_) | RepositoryError::NotFound(_)) => {
                        tracing::info!("startup: {name} was taken first");
                        return Err(Self::refused());
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            StartupStep::Reissue => (worker, false),
        };

        // 4 and 5. the token and the files; a claim made here is given back if either fails
        let response = match self.grant(&slot).await {
            Ok(response) => response,
            Err(e) => {
                if claimed_now {
                    self.release(&slot).await;
                }
                return Err(e);
            }
        };

        // 6. say it is up, last. `false` is no error: the reaper, or an earlier call, got there first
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
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use domain::{user::User, worker::Worker};
    use mockall::Sequence;
    use pkg::{
        auth::claims::{Username, WorkerId, WorkerInstanceId, JWT},
        types::{
            crypto::{Eth0x, EthSign},
            unit::Generation,
        },
    };

    use super::*;
    use crate::application::ports::{
        clients::{
            startup::MockStartupTicketVerifier, storage::MockStorageClient,
            worker_token::MockWorkerTokenIssuer,
        },
        repository::{user::MockUserRepository, worker::MockWorkerRepository},
    };

    const NOW: Timestamp = Timestamp(100_000);
    const ADDRESS: &str = "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266";
    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const MANIFEST: &str = r#"{ "files": [
        { "path": "lib.sh", "key": "setup/lib.sh", "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" },
        { "path": "files/nginx.conf", "key": "setup/files/nginx.conf" }
    ] }"#;

    struct Repos {
        user: MockUserRepository,
        worker: MockWorkerRepository,
    }
    impl HasUser for Repos {
        type User = MockUserRepository;
        fn user(&self) -> &Self::User {
            &self.user
        }
    }
    impl HasWorker for Repos {
        type Worker = MockWorkerRepository;
        fn worker(&self) -> &Self::Worker {
            &self.worker
        }
    }

    struct Clients {
        verifier: MockStartupTicketVerifier,
        issuer: MockWorkerTokenIssuer,
        storage: MockStorageClient,
    }
    impl HasStartupTicketVerifier for Clients {
        type TicketVerifier = MockStartupTicketVerifier;
        fn startup_ticket_verifier(&self) -> &Self::TicketVerifier {
            &self.verifier
        }
    }
    impl HasWorkerTokenIssuer for Clients {
        type Issuer = MockWorkerTokenIssuer;
        fn worker_token_issuer(&self) -> &Self::Issuer {
            &self.issuer
        }
    }
    impl HasModelStorage for Clients {
        type ModelStorage = MockStorageClient;
        fn model_storage(&self) -> &Self::ModelStorage {
            &self.storage
        }
    }

    fn creator(role: Role) -> User {
        User {
            username: Username("alice".into()),
            activated_at: Some(Timestamp(1)),
            address: Eth0x::eth(ADDRESS).unwrap(),
            created_at: Timestamp(1),
            last_login: None,
            role,
            models: vec![],
            attribution_ttl: None,
            is_owner: false,
        }
    }

    fn slot(
        id: &str,
        status: WorkerStatus,
        generation: u64,
        spawned_at: Timestamp,
        instance: Option<&str>,
    ) -> Worker {
        Worker {
            id: WorkerId(id.into()),
            platform: Platform::Dash,
            status,
            generation: Generation(generation),
            status_since: spawned_at,
            spawned_at,
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            last_activity: None,
            instance_id: instance.map(|i| WorkerInstanceId(i.into())),
        }
    }

    /// A signer who is a creator. Nothing else is expected: a call to anything not set up panics.
    fn base() -> (Repos, Clients) {
        let mut verifier = MockStartupTicketVerifier::new();
        verifier
            .expect_signer()
            .returning(|_, _, _, _| Ok(Eth0x::eth(ADDRESS).unwrap()));
        let mut user = MockUserRepository::new();
        user.expect_find().returning(|_| Ok(creator(Role::Creator)));
        (
            Repos {
                user,
                worker: MockWorkerRepository::new(),
            },
            Clients {
                verifier,
                issuer: MockWorkerTokenIssuer::new(),
                storage: MockStorageClient::new(),
            },
        )
    }

    fn get(repos: &mut Repos, worker: Worker) {
        repos
            .worker
            .expect_get()
            .withf(|id| id.0 == "dash1")
            .returning(move |_| Ok(worker.clone()));
    }

    fn list(repos: &mut Repos, others: Vec<Worker>) {
        repos
            .worker
            .expect_list_by_platform()
            .withf(|p| *p == Platform::Dash)
            .returning(move |_| Ok(others.clone()));
    }

    fn manifest_ok(clients: &mut Clients) {
        clients
            .storage
            .expect_read()
            .withf(|p| p.0 == MANIFEST_PATH)
            .returning(|_| Ok(MANIFEST.into()));
        clients
            .storage
            .expect_presigned_get()
            .times(2)
            .returning(|p, ttl| {
                assert_eq!(ttl, FILE_URL_TTL);
                Ok(format!("https://signed/{}", p.0))
            });
    }

    async fn run_with(
        repos: &Repos,
        clients: &Clients,
        name: &str,
        instance: &str,
        iat: Timestamp,
    ) -> Result<StartupResponse, DomainError> {
        let payload = StartupPayload {
            name: WorkerId(name.into()),
            instance_id: WorkerInstanceId(instance.into()),
            iat,
            signature: EthSign::try_from("0x1234").unwrap(),
        };
        StartupSvc::new(repos, clients, payload, NOW).exec().await
    }

    async fn run(
        repos: &Repos,
        clients: &Clients,
        iat: Timestamp,
    ) -> Result<StartupResponse, DomainError> {
        run_with(repos, clients, "dash1", "i-abc", iat).await
    }

    fn refused<T>(r: Result<T, DomainError>) -> bool {
        matches!(r, Err(DomainError::NotAllowed(m)) if m == "startup")
    }

    #[tokio::test]
    async fn a_free_slot_is_claimed_for_the_machine_then_given_a_token_and_files_and_marked_active()
    {
        let (mut repos, mut clients) = base();
        let mut order = Sequence::new();
        get(
            &mut repos,
            slot("dash1", WorkerStatus::Terminated, 4, Timestamp(0), None),
        );
        list(
            &mut repos,
            vec![
                slot("dash1", WorkerStatus::Terminated, 4, Timestamp(0), None),
                slot("dash2", WorkerStatus::Active, 2, NOW, Some("i-other")),
            ],
        );
        repos
            .worker
            .expect_claim_slot()
            .once()
            .in_sequence(&mut order)
            .withf(|id, i, _| id.0 == "dash1" && i.0 == "i-abc")
            .returning(|_, i, now| Ok(slot("dash1", WorkerStatus::Starting, 5, now, Some(&i.0))));
        clients
            .issuer
            .expect_issue()
            .once()
            .in_sequence(&mut order)
            // the generation the claim gave, and the whole lifetime of a fresh slot
            .withf(|w, g, life| w.0 == "dash1" && g.0 == 5 && life.0 == 10_800)
            .returning(|_, _, _| Ok(JWT("token".into())));
        manifest_ok(&mut clients);
        repos
            .worker
            .expect_transition()
            .once()
            .in_sequence(&mut order)
            .withf(|id, g, from, to, _| {
                id.0 == "dash1"
                    && g.0 == 5
                    && *from == WorkerStatus::Starting
                    && *to == WorkerStatus::Active
            })
            .returning(|_, _, _, _, _| Ok(true));

        let got = run(&repos, &clients, Timestamp(NOW.0 - 5)).await.unwrap();
        assert_eq!(got.token.0, "token");
        assert_eq!(got.expires_at, Timestamp(NOW.0 + 10_800));
        let paths: Vec<_> = got
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.url.as_str()))
            .collect();
        assert_eq!(
            paths,
            [
                ("lib.sh", "https://signed/setup/lib.sh"),
                ("files/nginx.conf", "https://signed/setup/files/nginx.conf")
            ]
        );
        assert_eq!(got.files[0].sha256.as_deref(), Some(SHA));
        assert_eq!(got.files[1].sha256, None);
    }

    #[tokio::test]
    async fn the_machine_that_holds_the_slot_gets_it_again_at_the_same_generation_with_what_is_left(
    ) {
        let (mut repos, mut clients) = base();
        // claimed 1 hour ago. No `list_by_platform` and no `claim_slot` expectation: a call panics.
        get(
            &mut repos,
            slot(
                "dash1",
                WorkerStatus::Starting,
                7,
                Timestamp(NOW.0 - 3_600),
                Some("i-abc"),
            ),
        );
        clients
            .issuer
            .expect_issue()
            .once()
            .withf(|w, g, life| w.0 == "dash1" && g.0 == 7 && life.0 == 7_200)
            .returning(|_, _, _| Ok(JWT("again".into())));
        manifest_ok(&mut clients);
        repos
            .worker
            .expect_transition()
            .once()
            .withf(|id, g, _, to, _| id.0 == "dash1" && g.0 == 7 && *to == WorkerStatus::Active)
            .returning(|_, _, _, _, _| Ok(true));
        let got = run(&repos, &clients, NOW).await.unwrap();
        assert_eq!(got.token.0, "again");
        assert_eq!(got.expires_at, Timestamp(NOW.0 + 7_200));
    }

    #[tokio::test]
    async fn an_active_slot_is_reissued_too_and_its_transition_being_a_no_op_is_no_error() {
        let (mut repos, mut clients) = base();
        get(
            &mut repos,
            slot(
                "dash1",
                WorkerStatus::Active,
                7,
                Timestamp(NOW.0 - 60),
                Some("i-abc"),
            ),
        );
        clients
            .issuer
            .expect_issue()
            .returning(|_, _, _| Ok(JWT("again".into())));
        manifest_ok(&mut clients);
        repos
            .worker
            .expect_transition()
            .returning(|_, _, _, _, _| Ok(false));
        assert!(run(&repos, &clients, NOW).await.is_ok());
    }

    #[tokio::test]
    async fn a_slot_held_by_another_machine_is_the_same_refusal() {
        for held_by in [Some("i-other"), None] {
            let (mut repos, clients) = base();
            get(
                &mut repos,
                slot("dash1", WorkerStatus::Active, 7, NOW, held_by),
            );
            assert!(refused(run(&repos, &clients, NOW).await), "{held_by:?}");
        }
    }

    #[tokio::test]
    async fn a_machine_that_holds_another_slot_is_not_given_a_second() {
        let (mut repos, clients) = base();
        get(
            &mut repos,
            slot("dash1", WorkerStatus::Terminated, 4, Timestamp(0), None),
        );
        list(
            &mut repos,
            vec![
                slot("dash1", WorkerStatus::Terminated, 4, Timestamp(0), None),
                slot("dash2", WorkerStatus::Active, 2, NOW, Some("i-abc")),
            ],
        );
        // no `claim_slot` expectation: a claim would panic
        assert!(refused(run(&repos, &clients, NOW).await));
    }

    #[tokio::test]
    async fn a_stale_ticket_or_a_strange_instance_id_is_refused_before_anything_is_looked_up() {
        // no expectation on the verifier: it is never asked
        let repos = Repos {
            user: MockUserRepository::new(),
            worker: MockWorkerRepository::new(),
        };
        let clients = Clients {
            verifier: MockStartupTicketVerifier::new(),
            issuer: MockWorkerTokenIssuer::new(),
            storage: MockStorageClient::new(),
        };
        for iat in [NOW.0 - 61, NOW.0 + 61] {
            assert!(
                refused(run(&repos, &clients, Timestamp(iat)).await),
                "{iat}"
            );
        }
        for bad in ["", "a b", "a/b", &"x".repeat(65)] {
            assert!(
                refused(run_with(&repos, &clients, "dash1", bad, NOW).await),
                "{bad:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_signature_that_does_not_verify_is_the_same_refusal() {
        let (mut repos, mut clients) = base();
        clients.verifier = MockStartupTicketVerifier::new();
        clients.verifier.expect_signer().returning(|_, _, _, _| {
            Err(DomainError::NotAllowed("whatever the adapter says".into()))
        });
        repos.user = MockUserRepository::new(); // never asked
        assert!(refused(run(&repos, &clients, NOW).await));
    }

    #[tokio::test]
    async fn only_a_creator_can_start_a_machine_and_a_wallet_that_is_no_user_is_the_same_refusal() {
        for role in [Role::Worker, Role::Api] {
            let (mut repos, clients) = base();
            repos.user = MockUserRepository::new();
            repos
                .user
                .expect_find()
                .returning(move |_| Ok(creator(role)));
            assert!(refused(run(&repos, &clients, NOW).await), "{role:?}");
        }
        let (mut repos, clients) = base();
        repos.user = MockUserRepository::new();
        repos
            .user
            .expect_find()
            .returning(|a| Err(RepositoryError::NotFound(Username(a.get().s.clone()))));
        assert!(refused(run(&repos, &clients, NOW).await));
    }

    #[tokio::test]
    async fn a_slot_that_is_not_there_or_not_dash_is_the_same_refusal() {
        let (mut repos, clients) = base();
        repos
            .worker
            .expect_get()
            .returning(|id| Err(RepositoryError::NotFound(id.clone())));
        assert!(refused(run(&repos, &clients, NOW).await));

        for platform in [Platform::Ec2, Platform::Local] {
            let (mut repos, clients) = base();
            let mut w = slot("dash1", WorkerStatus::Terminated, 1, Timestamp(0), None);
            w.platform = platform;
            get(&mut repos, w.clone());
            list(&mut repos, vec![w]);
            assert!(refused(run(&repos, &clients, NOW).await), "{platform:?}");
        }
    }

    #[tokio::test]
    async fn losing_the_race_for_the_slot_is_a_refusal_and_no_token_is_made() {
        let (mut repos, clients) = base();
        get(
            &mut repos,
            slot("dash1", WorkerStatus::Terminated, 4, Timestamp(0), None),
        );
        list(&mut repos, vec![]);
        repos.worker.expect_claim_slot().returning(|id, _, _| {
            Err(RepositoryError::Conflict(format!("{id} was claimed first")))
        });
        assert!(refused(run(&repos, &clients, NOW).await));
    }

    #[tokio::test]
    async fn a_failure_after_a_claim_gives_the_slot_back_and_never_says_it_is_active() {
        let (mut repos, mut clients) = base();
        get(
            &mut repos,
            slot("dash1", WorkerStatus::Terminated, 4, Timestamp(0), None),
        );
        list(&mut repos, vec![]);
        repos
            .worker
            .expect_claim_slot()
            .returning(|_, i, now| Ok(slot("dash1", WorkerStatus::Starting, 5, now, Some(&i.0))));
        clients
            .issuer
            .expect_issue()
            .returning(|_, _, _| Ok(JWT("t".into())));
        clients
            .storage
            .expect_read()
            .returning(|_| Err(DomainError::NotFound));
        // the only transition allowed is the give-back
        repos
            .worker
            .expect_transition()
            .once()
            .withf(|_, g, from, to, _| {
                g.0 == 5 && *from == WorkerStatus::Starting && *to == WorkerStatus::Terminated
            })
            .returning(|_, _, _, _, _| Ok(true));
        assert!(matches!(
            run(&repos, &clients, NOW).await,
            Err(DomainError::NotFound)
        ));
    }

    #[tokio::test]
    async fn a_bad_manifest_fails_the_call_and_a_reissue_does_not_release_what_it_did_not_claim() {
        let (mut repos, mut clients) = base();
        get(
            &mut repos,
            slot(
                "dash1",
                WorkerStatus::Starting,
                7,
                Timestamp(NOW.0 - 60),
                Some("i-abc"),
            ),
        );
        clients
            .issuer
            .expect_issue()
            .returning(|_, _, _| Ok(JWT("t".into())));
        clients
            .storage
            .expect_read()
            .returning(|_| Ok(r#"{ "files": [ { "path": "../x", "key": "k" } ] }"#.into()));
        // no transition expected at all: not Active, and not Terminated either
        assert!(matches!(
            run(&repos, &clients, NOW).await,
            Err(DomainError::ValidationError(_))
        ));
    }

    #[tokio::test]
    async fn a_slot_past_its_lifetime_gets_no_token() {
        let (mut repos, clients) = base();
        get(
            &mut repos,
            slot(
                "dash1",
                WorkerStatus::Active,
                7,
                Timestamp(NOW.0 - 10_800),
                Some("i-abc"),
            ),
        );
        assert!(refused(run(&repos, &clients, NOW).await));
    }

    #[tokio::test]
    async fn a_store_that_cant_be_reached_is_an_error_and_never_a_pass() {
        let (mut repos, clients) = base();
        repos.user = MockUserRepository::new();
        repos
            .user
            .expect_find()
            .returning(|_| Err(RepositoryError::Disconnected("down".into())));
        assert!(matches!(
            run(&repos, &clients, NOW).await,
            Err(DomainError::Disconnected(_))
        ));

        let (mut repos, clients) = base();
        get(
            &mut repos,
            slot("dash1", WorkerStatus::Terminated, 4, Timestamp(0), None),
        );
        repos
            .worker
            .expect_list_by_platform()
            .returning(|_| Err(RepositoryError::Disconnected("down".into())));
        assert!(matches!(
            run(&repos, &clients, NOW).await,
            Err(DomainError::Disconnected(_))
        ));
    }
}

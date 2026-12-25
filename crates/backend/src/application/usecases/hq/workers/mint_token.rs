use domain::{ctx::Context, errors::DomainError, worker::Platform};
use dto::resources::workers::{MintWorkerTokenPayload, MintWorkerTokenResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::{Second, Timestamp, TimestampMS},
};

use crate::application::ports::{
    clients::{container::HasWorkerTokenIssuer, worker_token::WorkerTokenIssuer},
    repository::{
        container::{HasUser, HasWorker},
        user::UserRepository,
        worker::WorkerRepository,
    },
    usecase::UsecaseAPI,
};

/// How long a token made by hand lasts. It is pasted into the machine's env and not renewed; when
/// it expires the api says so on Discord, at the next upload.
pub const LOCAL_TOKEN_LIFETIME: Second = Second(30 * 86_400);

trait_repos!(MintWorkerTokenRepos, HasUser, HasWorker);
trait_clients!(MintWorkerTokenClients, HasWorkerTokenIssuer);

/// `POST /hq/workers/token`: a token for a machine of the owner's that is not spawned
/// (`Platform::Local`), for the generation its slot is at. The api makes it, so the secret that
/// signs tokens (and user sessions) never leaves the api.
///
/// # What it does
///
/// 1. `ctx.auth()`, and `user().get(..).is_owner`: anyone else is `NotAllowed`, and so is a
///    worker's token (it has no `auth`).
/// 2. `worker().get(payload.name)`. No such slot is `NotFound`.
/// 3. **Only `Local`**: any other platform is `NotAllowed`. A spawned machine's token comes from
///    its claim (spawn or dash init), and one made here would skip it.
/// 4. `worker_token_issuer().issue(name, generation, LOCAL_TOKEN_LIFETIME)`;
///    `expires_at = now + LOCAL_TOKEN_LIFETIME`.
///
/// It writes nothing: the status of a `Local` slot is not looked at (`Worker::accepts`), and
/// bumping `generation` on the row by hand revokes every token of that slot. The token is never
/// logged.
// PARKED(ledger-mint): the owner signs for a token with their Ledger instead of a login session.
// See `todos/parked.md`.
pub struct MintWorkerTokenSvc<'a, R: MintWorkerTokenRepos, C: MintWorkerTokenClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: MintWorkerTokenPayload,
    now: TimestampMS,
}

impl<'a, R: MintWorkerTokenRepos, C: MintWorkerTokenClients> MintWorkerTokenSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: MintWorkerTokenPayload,
        now: TimestampMS,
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

impl<R: MintWorkerTokenRepos, C: MintWorkerTokenClients> UsecaseAPI<MintWorkerTokenResponse>
    for MintWorkerTokenSvc<'_, R, C>
{
    async fn exec(&self) -> Result<MintWorkerTokenResponse, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        if !self.repos.user().get(&auth.username).await?.is_owner {
            return Err(DomainError::NotAllowed(
                "only the owner can make a worker token".into(),
            ));
        }
        let worker = self.repos.worker().get(&self.payload.name).await?;
        if worker.platform() != Platform::Local {
            return Err(DomainError::NotAllowed(format!(
                "a token is made by hand for a local slot only, {} is {}",
                self.payload.name.0,
                worker.platform()
            )));
        }
        let token = self.clients.worker_token_issuer().issue(
            &self.payload.name,
            worker.generation,
            LOCAL_TOKEN_LIFETIME,
        )?;
        Ok(MintWorkerTokenResponse {
            token,
            expires_at: Timestamp(self.now.0 / 1_000 + LOCAL_TOKEN_LIFETIME.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        user::{Role, User},
        worker::{Worker, WorkerStatus},
    };
    use pkg::{
        auth::claims::{AuthClaims, Username, WorkerClaims, WorkerId, JWT},
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, unit::Generation},
    };

    use super::*;
    use crate::application::ports::{
        clients::worker_token::MockWorkerTokenIssuer,
        repository::{
            user::MockUserRepository,
            worker::{MockWorkerRepository, WorkerError},
        },
    };
    use domain::worker::Engine;

    const NOW: TimestampMS = TimestampMS(1_795_996_800_000);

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

    struct Clients(MockWorkerTokenIssuer);

    impl HasWorkerTokenIssuer for Clients {
        type Issuer = MockWorkerTokenIssuer;
        fn worker_token_issuer(&self) -> &Self::Issuer {
            &self.0
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn alice() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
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
                role: Role::default(),
                models: vec![],
                attribution_ttl: None,
                is_owner,
            })
        });
        repo
    }

    fn slots(platform: Platform) -> MockWorkerRepository {
        let mut repo = MockWorkerRepository::new();
        repo.expect_get().returning(move |id| {
            Ok(Worker {
                id: id.clone(),
                engine: match platform {
                    Platform::Local => Engine::Local,
                    Platform::Ec2 => Engine::Ec2,
                    _ => Engine::Rtx4090,
                },
                vendor: (platform == Platform::Dash)
                    .then(|| domain::commands::ssh::SshProvider("dash".into())),
                status: WorkerStatus::Terminated,
                generation: Generation(7),
                status_since: Timestamp(1),
                spawned_at: Timestamp(1),
                attribution_ttl: None,
                maximum_lifetime: None,
                inactivity_tolerance: None,
                last_activity: None,
                instance_id: None,
            })
        });
        repo
    }

    /// an issuer without expectations panics if a token is made
    async fn exec(
        repos: Repos,
        issuer: MockWorkerTokenIssuer,
        ctx: &Context,
    ) -> Result<MintWorkerTokenResponse, DomainError> {
        let payload = MintWorkerTokenPayload {
            name: WorkerId("pc".into()),
        };
        MintWorkerTokenSvc::new(&repos, &Clients(issuer), ctx, payload, NOW)
            .exec()
            .await
    }

    #[tokio::test]
    async fn the_owner_gets_a_token_for_the_slots_generation_and_its_expiry(
    ) -> Result<(), DomainError> {
        let mut issuer = MockWorkerTokenIssuer::new();
        issuer
            .expect_issue()
            .withf(|id, generation, lifetime| {
                id.0 == "pc" && *generation == Generation(7) && *lifetime == LOCAL_TOKEN_LIFETIME
            })
            .once()
            .returning(|_, _, _| Ok(JWT("minted".into())));
        let repos = Repos(users(true), slots(Platform::Local));
        let response = exec(repos, issuer, &alice()).await?;
        assert_eq!(response.token.0, "minted");
        assert_eq!(response.expires_at.0, NOW.0 / 1_000 + 30 * 86_400);
        Ok(())
    }

    #[tokio::test]
    async fn anyone_but_the_owner_is_refused() {
        let repos = Repos(users(false), MockWorkerRepository::new());
        let result = exec(repos, MockWorkerTokenIssuer::new(), &alice()).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn a_worker_token_cannot_make_another() {
        let claims = WorkerClaims {
            worker: WorkerId("pc".into()),
            generation: Generation(7),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        let repos = Repos(MockUserRepository::new(), MockWorkerRepository::new());
        let ctx = Context::for_worker(claims, trace_id());
        let result = exec(repos, MockWorkerTokenIssuer::new(), &ctx).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn a_spawned_platforms_slot_is_refused() {
        for platform in [Platform::Ec2, Platform::Dash] {
            let repos = Repos(users(true), slots(platform));
            let result = exec(repos, MockWorkerTokenIssuer::new(), &alice()).await;
            assert!(matches!(result, Err(DomainError::NotAllowed(_))));
        }
    }

    #[tokio::test]
    async fn an_unknown_slot_is_not_found() {
        let mut workers = MockWorkerRepository::new();
        workers
            .expect_get()
            .returning(|id| Err(WorkerError::NotFound(id.clone())));
        let repos = Repos(users(true), workers);
        let result = exec(repos, MockWorkerTokenIssuer::new(), &alice()).await;
        assert!(matches!(result, Err(DomainError::NotFound)));
    }
}

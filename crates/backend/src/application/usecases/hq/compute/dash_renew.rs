use domain::{
    ctx::Context,
    errors::DomainError,
    worker::{
        startup::{held_slot, is_plain_instance_id, renew_command},
        Platform, WorkerInstanceId,
    },
};
use dto::resources::dash::{RenewDashPayload, RenewDashResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use super::{assert_owner, renewed_token};
use crate::application::ports::{
    clients::{
        container::{HasDash, HasRemoteShell, HasWorkerTokenIssuer},
        dash::DashClient,
        remote_shell::RemoteShell,
    },
    repository::{
        container::{HasUser, HasWorker},
        worker::WorkerRepository,
    },
    usecase::UsecaseAPI,
};

trait_repos!(RenewDashRepos, HasUser, HasWorker);
trait_clients!(
    RenewDashClients,
    HasDash,
    HasRemoteShell,
    HasWorkerTokenIssuer
);

/// `POST /hq/compute/dash/renew`: gives a machine that is set up a full lifetime and a new token,
/// without installing anything.
///
/// # What it does, in this order (the order is the design)
///
/// 1. The owner only, and `is_plain_instance_id`.
/// 2. `held_slot(worker().list_by_platform(Dash), Dash, instance)`. `None` is `Prerequisite`
///    (init it). Nothing is ever claimed or released here.
/// 3. `dash().ssh_endpoint(instance)`, which must be reachable, then `remote_shell().run(..)` of
///    `true`: a machine that can't be logged into fails before anything is written.
/// 4. `worker().renew_generation(id, generation, now)`. `None` is `Conflict` (it changed: ask again).
/// 5. `token_lifetime` of the new row (a full one), `worker_token_issuer().issue(..)` for its
///    generation.
/// 6. `remote_shell().run(instance, endpoint, renew_command(), the token)`.
///
/// # Failure policy
///
/// A failure in 5 or 6 leaves the generation moved: the machine's token is refused until another
/// renew gets through. It is not undone. Repeating is safe, each one is a new generation.
///
/// Our clock only: if dash ends a rental by itself, this does not move that (unknown). The reaper
/// may end a machine it read just before the write.
pub struct RenewDashSvc<'a, R: RenewDashRepos, C: RenewDashClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: RenewDashPayload,
    now: Timestamp,
}

impl<'a, R: RenewDashRepos, C: RenewDashClients> RenewDashSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: RenewDashPayload,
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

impl<R: RenewDashRepos, C: RenewDashClients> UsecaseAPI<RenewDashResponse>
    for RenewDashSvc<'_, R, C>
{
    async fn exec(&self) -> Result<RenewDashResponse, DomainError> {
        assert_owner(self.repos, self.ctx).await?;
        let instance = WorkerInstanceId(self.payload.instance_id.0.clone());
        if !is_plain_instance_id(&instance) {
            return Err(DomainError::ValidationError("not an instance id".into()));
        }
        let workers = self.repos.worker();
        let slots = workers.list_by_platform(Platform::Dash).await?;
        let slot = held_slot(&slots, Platform::Dash, &instance).ok_or_else(|| {
            DomainError::Prerequisite("this machine holds no slot: init it".into())
        })?;
        let endpoint = self
            .clients
            .dash()
            .ssh_endpoint(&self.payload.instance_id)
            .await?;
        if !endpoint.is_reachable() {
            return Err(DomainError::Prerequisite("still booting".into()));
        }
        let shell = self.clients.remote_shell();
        // a machine that can't be logged into fails here, with its token still good
        shell
            .run(&self.payload.instance_id, &endpoint, "true", &[])
            .await?;
        let (token, expires_at) =
            renewed_token(workers, self.clients.worker_token_issuer(), slot, self.now).await?;
        shell
            .run(
                &self.payload.instance_id,
                &endpoint,
                &renew_command(),
                token.0.as_bytes(),
            )
            .await?;
        Ok(RenewDashResponse {
            worker: slot.id.clone(),
            expires_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use domain::commands::dash::{DashInstanceId, DashSshEndpoint};
    use domain::{
        user::{Role, User},
        worker::{Worker, WorkerStatus},
    };
    use mockall::Sequence;
    use pkg::{
        auth::claims::{AuthClaims, Username, WorkerId, JWT},
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, unit::Generation},
    };

    use super::*;
    use crate::application::ports::{
        clients::{
            dash::MockDashClient, remote_shell::MockRemoteShell,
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
        issuer: MockWorkerTokenIssuer,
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
            shell: MockRemoteShell::new(),
            issuer: MockWorkerTokenIssuer::new(),
        }
    }

    fn slot(generation: u64, instance: &str) -> Worker {
        Worker {
            id: WorkerId("slot1".into()),
            platform: Platform::Dash,
            status: WorkerStatus::Active,
            generation: Generation(generation),
            status_since: NOW,
            spawned_at: NOW,
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            last_activity: None,
            instance_id: Some(WorkerInstanceId(instance.into())),
        }
    }

    /// a table where the machine `instance` holds a slot at generation 5
    fn held(instance: &'static str) -> MockWorkerRepository {
        let mut repo = MockWorkerRepository::new();
        repo.expect_list_by_platform()
            .returning(move |_| Ok(vec![slot(5, instance)]));
        repo
    }

    async fn exec(
        is_owner: bool,
        worker: MockWorkerRepository,
        clients: &Clients,
    ) -> Result<RenewDashResponse, DomainError> {
        let mut users = MockUserRepository::new();
        users.expect_get().returning(move |_| {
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
        let repos = Repos(users, worker);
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
        let payload = RenewDashPayload {
            instance_id: DashInstanceId("box".into()),
        };
        RenewDashSvc::new(&repos, clients, &ctx, payload, NOW)
            .exec()
            .await
    }

    #[tokio::test]
    async fn the_machine_is_reached_before_the_generation_moves_and_then_given_the_new_token() {
        let mut c = clients();
        let mut repo = held("box");
        let mut order = Sequence::new();
        c.dash.expect_ssh_endpoint().returning(|_| {
            Ok(DashSshEndpoint {
                ip: "203.0.113.7".parse().unwrap(),
                port: 22,
                username: "root".into(),
                password: "p".into(),
                unreachable_reason: None,
            })
        });
        c.shell
            .expect_run()
            .once()
            .in_sequence(&mut order)
            .withf(|_, _, command, input| command == "true" && input.is_empty())
            .returning(|_, _, _, _| Ok(()));
        repo.expect_renew_generation()
            .once()
            .in_sequence(&mut order)
            .withf(|id, generation, now| id.0 == "slot1" && generation.0 == 5 && *now == NOW)
            .returning(|_, _, _| Ok(Some(slot(6, "box"))));
        c.issuer
            .expect_issue()
            .once()
            .withf(|_, generation, lifetime| generation.0 == 6 && lifetime.0 == 10_800)
            .returning(|_, _, _| Ok(JWT("new-token".into())));
        c.shell
            .expect_run()
            .once()
            .in_sequence(&mut order)
            .withf(|_, _, command, input| command == renew_command() && input == b"new-token")
            .returning(|_, _, _, _| Ok(()));
        let done = exec(true, repo, &c).await.unwrap();
        assert_eq!(done.worker.0, "slot1");
        assert_eq!(done.expires_at.0, NOW.0 + 10_800);
    }

    #[tokio::test]
    async fn only_the_owner_may() {
        let result = exec(false, MockWorkerRepository::new(), &clients()).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn a_machine_that_holds_no_slot_claims_none() {
        let result = exec(true, held("other"), &clients()).await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }

    #[tokio::test]
    async fn a_machine_that_cannot_be_reached_keeps_its_token() {
        let mut c = clients();
        c.dash.expect_ssh_endpoint().returning(|_| {
            Ok(DashSshEndpoint {
                ip: "203.0.113.7".parse().unwrap(),
                port: 22,
                username: "root".into(),
                password: "p".into(),
                unreachable_reason: None,
            })
        });
        c.shell
            .expect_run()
            .returning(|_, _, _, _| Err(DomainError::Disconnected("ssh".into())));
        // no `renew_generation` is expected: a call would panic
        let result = exec(true, held("box"), &c).await;
        assert!(matches!(result, Err(DomainError::Disconnected(_))));
    }

    #[tokio::test]
    async fn a_slot_that_changed_under_it_gets_no_token() {
        let mut c = clients();
        c.dash.expect_ssh_endpoint().returning(|_| {
            Ok(DashSshEndpoint {
                ip: "203.0.113.7".parse().unwrap(),
                port: 22,
                username: "root".into(),
                password: "p".into(),
                unreachable_reason: None,
            })
        });
        c.shell.expect_run().once().returning(|_, _, _, _| Ok(()));
        let mut repo = held("box");
        repo.expect_renew_generation().returning(|_, _, _| Ok(None));
        assert!(exec(true, repo, &c).await.is_err());
    }
}

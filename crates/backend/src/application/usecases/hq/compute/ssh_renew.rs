use domain::{
    ctx::Context,
    errors::DomainError,
    worker::{
        startup::{held_slot, is_plain_instance_id, renew_command},
        Platform,
    },
};
use dto::resources::ssh::{RenewSshPayload, RenewSshResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use super::{assert_owner, assert_public_address, renewed_token, ssh_target};
use crate::application::ports::{
    clients::{
        container::{HasRemoteShell, HasSshKeys, HasWorkerTokenIssuer},
        remote_shell::RemoteShell,
    },
    repository::{
        container::{HasUser, HasWorker},
        worker::WorkerRepository,
    },
    usecase::UsecaseAPI,
};

trait_repos!(RenewSshRepos, HasUser, HasWorker);
trait_clients!(
    RenewSshClients,
    HasSshKeys,
    HasRemoteShell,
    HasWorkerTokenIssuer
);

/// `POST /hq/compute/ssh/renew`: as `RenewDashSvc`, for a machine rented by hand: the login comes
/// from the request and the slots are `Platform::Ssh`'s.
///
/// 1. The owner only, `is_plain_instance_id`, and `SshTarget::assert_public` before the login is
///    looked at.
/// 2. The login, as init's (`ssh_keys().key(provider)` for a key).
/// 3. `held_slot(.., Ssh, instance)`. `None` is `Prerequisite` (init it).
/// 4. `remote_shell().run_as(target, "true", &[])`, before anything is written.
/// 5. `worker().renew_generation(..)`, the token, and `run_as(target, renew_command(), the token)`.
///
/// Failure policy and limits are `RenewDashSvc`'s. A slot whose lifetime ran out but that is
/// still held is renewed. The password, key and token are never logged or returned.
pub struct RenewSshSvc<'a, R: RenewSshRepos, C: RenewSshClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: RenewSshPayload,
    now: Timestamp,
}

impl<'a, R: RenewSshRepos, C: RenewSshClients> RenewSshSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: RenewSshPayload,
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

impl<R: RenewSshRepos, C: RenewSshClients> UsecaseAPI<RenewSshResponse> for RenewSshSvc<'_, R, C> {
    async fn exec(&self) -> Result<RenewSshResponse, DomainError> {
        assert_owner(self.repos, self.ctx).await?;
        let instance = &self.payload.instance_id;
        if !is_plain_instance_id(instance) {
            return Err(DomainError::ValidationError("not an instance id".into()));
        }
        assert_public_address(self.payload.ip, self.payload.port)?;
        let target = ssh_target(
            self.clients.ssh_keys(),
            &self.payload.provider,
            self.payload.ip,
            self.payload.port,
            &self.payload.login,
            &self.payload.host_key,
        )
        .await?;
        let workers = self.repos.worker();
        let slots = workers.list_by_platform(Platform::Ssh).await?;
        let slot = held_slot(&slots, Platform::Ssh, instance).ok_or_else(|| {
            DomainError::Prerequisite("this machine holds no slot: init it".into())
        })?;
        let shell = self.clients.remote_shell();
        // a machine that can't be logged into fails here, with its token still good
        shell.run_as(&target, "true", &[]).await?;
        let (token, expires_at) =
            renewed_token(workers, self.clients.worker_token_issuer(), slot, self.now).await?;
        shell
            .run_as(&target, &renew_command(), token.0.as_bytes())
            .await?;
        Ok(RenewSshResponse {
            worker: slot.id.clone(),
            expires_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use domain::commands::ssh::SshProvider;
    use domain::{
        user::{Role, User},
        worker::{Worker, WorkerInstanceId, WorkerStatus},
    };
    use dto::resources::ssh::InitSshLogin;
    use mockall::Sequence;
    use pkg::{
        auth::claims::{AuthClaims, Username, WorkerId, JWT},
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, unit::Generation},
    };

    use super::*;
    use crate::application::ports::{
        clients::{
            remote_shell::MockRemoteShell, ssh_keys::MockSshKeys,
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
        keys: MockSshKeys,
        shell: MockRemoteShell,
        issuer: MockWorkerTokenIssuer,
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

    impl HasWorkerTokenIssuer for Clients {
        type Issuer = MockWorkerTokenIssuer;
        fn worker_token_issuer(&self) -> &Self::Issuer {
            &self.issuer
        }
    }

    /// no expectation set: a call to anything panics
    fn clients() -> Clients {
        Clients {
            keys: MockSshKeys::new(),
            shell: MockRemoteShell::new(),
            issuer: MockWorkerTokenIssuer::new(),
        }
    }

    fn slot(generation: u64, instance: &str) -> Worker {
        Worker {
            id: WorkerId("slot1".into()),
            platform: Platform::Ssh,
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
    ) -> Result<RenewSshResponse, DomainError> {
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
        let payload = RenewSshPayload {
            instance_id: WorkerInstanceId("box".into()),
            provider: SshProvider("rackloom".into()),
            ip: "8.8.8.8".parse().unwrap(),
            port: 22,
            login: InitSshLogin::Password {
                username: "root".into(),
                password: "p".into(),
            },
            host_key: None,
        };
        RenewSshSvc::new(&repos, clients, &ctx, payload, NOW)
            .exec()
            .await
    }

    #[tokio::test]
    async fn the_machine_is_reached_before_the_generation_moves_and_then_given_the_new_token() {
        let mut c = clients();
        let mut repo = held("box");
        let mut order = Sequence::new();
        c.shell
            .expect_run_as()
            .once()
            .in_sequence(&mut order)
            .withf(|_, command, input| command == "true" && input.is_empty())
            .returning(|_, _, _| Ok(()));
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
            .expect_run_as()
            .once()
            .in_sequence(&mut order)
            .withf(|_, command, input| command == renew_command() && input == b"new-token")
            .returning(|_, _, _| Ok(()));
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
        c.shell
            .expect_run_as()
            .returning(|_, _, _| Err(DomainError::Disconnected("ssh".into())));
        // no `renew_generation` is expected: a call would panic
        let result = exec(true, held("box"), &c).await;
        assert!(matches!(result, Err(DomainError::Disconnected(_))));
    }

    #[tokio::test]
    async fn a_slot_that_changed_under_it_gets_no_token() {
        let mut c = clients();
        c.shell.expect_run_as().once().returning(|_, _, _| Ok(()));
        let mut repo = held("box");
        repo.expect_renew_generation().returning(|_, _, _| Ok(None));
        assert!(exec(true, repo, &c).await.is_err());
    }
}

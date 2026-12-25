use domain::{
    ctx::Context,
    errors::DomainError,
    worker::{
        startup::{renew_command, token_lifetime},
        WorkerStatus,
    },
};
use dto::resources::workers::{RenewWorkerPayload, WorkerLeaseResponse};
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
    clients::{remote_shell::RemoteShell, worker_token::WorkerTokenIssuer},
    repository::container::{HasUser, HasWorker},
    repository::worker::WorkerRepository,
    usecase::UsecaseAPI,
};

trait_repos!(RenewWorkerRepos, HasUser, HasWorker);
trait_clients!(
    RenewWorkerClients,
    HasDash,
    HasSshKeys,
    HasRemoteShell,
    HasDashBootstrap,
    HasModelStorage,
    HasWorkerTokenIssuer
);

/// `POST /hq/workers/renew`: the owner only. The slot `worker` (a free one is
/// `Prerequisite("init it")`, nothing is claimed) gets a new generation and a full lifetime, and
/// the new token is given to the machine by the renew command. The login is `login_source` of the
/// row's `vendor`, and the dash api is asked about the row's `instance_id`. **If it fails after
/// the write, the machine has no working token until it is renewed again.**
///
/// A given `ssh` is not checked against the slot: the address of another box than the one holding
/// it would get the token, and the holder would be cut off.
pub struct RenewWorkerSvc<'a, R: RenewWorkerRepos, C: RenewWorkerClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: RenewWorkerPayload,
    now: Timestamp,
}

impl<'a, R: RenewWorkerRepos, C: RenewWorkerClients> RenewWorkerSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: RenewWorkerPayload,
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

impl<R: RenewWorkerRepos, C: RenewWorkerClients> UsecaseAPI<WorkerLeaseResponse>
    for RenewWorkerSvc<'_, R, C>
{
    async fn exec(&self) -> Result<WorkerLeaseResponse, DomainError> {
        assert_owner(self.repos, self.ctx).await?;
        let slots = self.repos.worker();
        let slot = slots.get(&self.payload.worker).await?;
        let (Some(vendor), Some(instance), false) = (
            &slot.vendor,
            &slot.instance_id,
            slot.status == WorkerStatus::Terminated,
        ) else {
            return Err(DomainError::Prerequisite(format!(
                "{} holds no machine: init it",
                slot.id
            )));
        };
        let target = external_target(
            self.clients.ssh_keys(),
            self.clients.dash(),
            vendor,
            instance,
            self.payload.ssh.as_ref(),
        )
        .await?;
        let shell = self.clients.remote_shell();
        // a machine that can't be logged into fails here, with its token still good
        shell.run_as(&target, "true", &[]).await?;
        let renewed = slots
            .renew_generation(&slot.id, slot.generation, self.now)
            .await?
            .ok_or_else(|| {
                conflict(format!(
                    "{} changed while being renewed: try again",
                    slot.id
                ))
            })?;
        let lifetime = token_lifetime(&renewed, self.now)
            .ok_or_else(|| DomainError::Prerequisite(format!("{} has no lifetime", renewed.id)))?;
        let token =
            self.clients
                .worker_token_issuer()
                .issue(&renewed.id, renewed.generation, lifetime)?;
        shell
            .run_as(&target, &renew_command(), token.0.as_bytes())
            .await?;
        Ok(WorkerLeaseResponse {
            engine: renewed.engine,
            expires_at: Timestamp(self.now.0.saturating_add(lifetime.0)),
            inactivity_tolerance: renewed.inactivity_tolerance(),
            worker: renewed.id,
        })
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        commands::ssh::SshProvider,
        user::{Role, User},
        worker::{Engine, Worker, WorkerInstanceId},
    };
    use dto::resources::workers::{InitSshLogin, SshAccess};
    use mockall::Sequence;
    use pkg::{
        auth::claims::{AuthClaims, Username, WorkerId, JWT},
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, unit::Generation},
    };

    use super::*;
    use crate::application::ports::{
        clients::{
            dash::MockDashClient, remote_shell::MockRemoteShell, ssh_keys::MockSshKeys,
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
        keys: MockSshKeys,
        shell: MockRemoteShell,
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
            unreachable!("a renew installs nothing")
        }
    }
    impl HasModelStorage for Clients {
        type ModelStorage = crate::application::ports::clients::storage::MockStorageClient;
        fn model_storage(&self) -> &Self::ModelStorage {
            unreachable!("a renew sends no files")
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
            issuer: MockWorkerTokenIssuer::new(),
        }
    }

    fn slot(status: WorkerStatus, generation: u64) -> Worker {
        Worker {
            id: WorkerId("slot-1".into()),
            engine: Engine::Rtx4090,
            status,
            generation: Generation(generation),
            status_since: NOW,
            spawned_at: NOW,
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            last_activity: None,
            vendor: Some(SshProvider("rackloom".into())),
            instance_id: Some(WorkerInstanceId("box".into())),
        }
    }

    fn table(status: WorkerStatus) -> MockWorkerRepository {
        let mut repo = MockWorkerRepository::new();
        repo.expect_get().returning(move |_| Ok(slot(status, 5)));
        repo
    }

    async fn exec(
        worker: MockWorkerRepository,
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
        let payload = RenewWorkerPayload {
            worker: WorkerId("slot-1".into()),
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
        RenewWorkerSvc::new(&repos, clients, &ctx, payload, NOW)
            .exec()
            .await
    }

    #[tokio::test]
    async fn the_machine_is_reached_before_the_generation_moves_and_then_given_the_new_token() {
        let mut order = Sequence::new();
        let mut repo = table(WorkerStatus::Active);
        let mut clients = clients();
        clients
            .shell
            .expect_run_as()
            .withf(|_, command, _| command == "true")
            .once()
            .in_sequence(&mut order)
            .returning(|_, _, _| Ok(()));
        repo.expect_renew_generation()
            .once()
            .in_sequence(&mut order)
            .returning(|_, _, _| Ok(Some(slot(WorkerStatus::Active, 6))));
        clients
            .issuer
            .expect_issue()
            .withf(|_, generation, _| *generation == Generation(6))
            .once()
            .in_sequence(&mut order)
            .returning(|_, _, _| Ok(JWT("new-token".into())));
        clients
            .shell
            .expect_run_as()
            .withf(|_, command, input| command == renew_command() && input == b"new-token")
            .once()
            .in_sequence(&mut order)
            .returning(|_, _, _| Ok(()));
        let renewed = exec(repo, &clients).await.unwrap();
        assert_eq!(renewed.worker.0, "slot-1");
    }

    #[tokio::test]
    async fn a_machine_that_cannot_be_reached_keeps_its_token() {
        let mut clients = clients();
        clients
            .shell
            .expect_run_as()
            .once()
            .returning(|_, _, _| Err(DomainError::Disconnected("no route".into())));
        // no renew_generation expected: a call would panic
        assert!(exec(table(WorkerStatus::Active), &clients).await.is_err());
    }

    #[tokio::test]
    async fn a_free_slot_is_not_renewed() {
        let result = exec(table(WorkerStatus::Terminated), &clients()).await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }
}

use domain::{
    ctx::Context,
    errors::DomainError,
    worker::{Platform, WorkerStatus},
};
use dto::resources::ssh::{ResetSshPayload, ResetSshResponse};
use pkg::{macros::trait_repos, types::time::Timestamp};

use super::assert_owner;
use crate::application::ports::{
    repository::{
        container::{HasUser, HasWorker},
        worker::WorkerRepository,
    },
    usecase::UsecaseAPI,
};

trait_repos!(ResetSshRepos, HasUser, HasWorker);

/// `POST /hq/compute/ssh/reset` (owner only): frees held `Platform::Ssh` slots, what was done by
/// hand in the table before. Only ssh: those machines are on no platform that could say they are
/// gone.
///
/// A freed slot refuses its machine's token at once. **The machine itself is not touched and keeps
/// running** (and billing). A slot that changed since it was read is left alone, and is not in
/// `freed`. A `worker` that is not an ssh slot is `ValidationError`.
pub struct ResetSshSvc<'a, R: ResetSshRepos> {
    repos: &'a R,
    ctx: &'a Context,
    payload: ResetSshPayload,
    now: Timestamp,
}

impl<'a, R: ResetSshRepos> ResetSshSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: ResetSshPayload, now: Timestamp) -> Self {
        Self {
            repos,
            ctx,
            payload,
            now,
        }
    }
}

impl<R: ResetSshRepos> UsecaseAPI<ResetSshResponse> for ResetSshSvc<'_, R> {
    async fn exec(&self) -> Result<ResetSshResponse, DomainError> {
        assert_owner(self.repos, self.ctx).await?;
        let workers = self.repos.worker();
        let mut slots = workers.list_by_platform(Platform::Ssh).await?;
        if let Some(worker) = &self.payload.worker {
            slots.retain(|slot| slot.id == *worker);
            if slots.is_empty() {
                return Err(DomainError::ValidationError(format!(
                    "{worker} is not an ssh slot"
                )));
            }
        }
        let mut freed = Vec::new();
        for slot in slots {
            if slot.status == WorkerStatus::Terminated {
                continue;
            }
            let done = workers
                .transition(
                    &slot.id,
                    slot.generation,
                    slot.status,
                    WorkerStatus::Terminated,
                    self.now,
                )
                .await?;
            if done {
                freed.push(slot.id);
            }
        }
        Ok(ResetSshResponse { freed })
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        user::{Role, User},
        worker::Worker,
    };
    use pkg::{
        auth::claims::{AuthClaims, Username, WorkerId},
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, unit::Generation},
    };

    use super::*;
    use crate::application::ports::repository::{
        user::MockUserRepository, worker::MockWorkerRepository,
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

    fn slot(id: &str, status: WorkerStatus) -> Worker {
        Worker {
            id: WorkerId(id.into()),
            platform: Platform::Ssh,
            status,
            generation: Generation(5),
            status_since: NOW,
            spawned_at: NOW,
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            last_activity: None,
            instance_id: None,
        }
    }

    /// two held slots and a free one
    fn table() -> MockWorkerRepository {
        let mut repo = MockWorkerRepository::new();
        repo.expect_list_by_platform().returning(|_| {
            Ok(vec![
                slot("ssh1", WorkerStatus::Active),
                slot("ssh2", WorkerStatus::Starting),
                slot("ssh3", WorkerStatus::Terminated),
            ])
        });
        repo
    }

    async fn exec(
        is_owner: bool,
        repo: MockWorkerRepository,
        worker: Option<&str>,
    ) -> Result<ResetSshResponse, DomainError> {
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
        let repos = Repos(users, repo);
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
        let payload = ResetSshPayload {
            worker: worker.map(|w| WorkerId(w.into())),
        };
        ResetSshSvc::new(&repos, &ctx, payload, NOW).exec().await
    }

    fn ids(done: ResetSshResponse) -> Vec<String> {
        done.freed.into_iter().map(|w| w.0).collect()
    }

    #[tokio::test]
    async fn every_held_slot_is_freed_when_none_is_named() {
        let mut repo = table();
        repo.expect_transition()
            .times(2)
            .withf(|_, g, _, to, _| g.0 == 5 && *to == WorkerStatus::Terminated)
            .returning(|_, _, _, _, _| Ok(true));
        let done = exec(true, repo, None).await.unwrap();
        assert_eq!(ids(done), ["ssh1", "ssh2"]);
    }

    #[tokio::test]
    async fn only_the_named_slot_is_freed() {
        let mut repo = table();
        repo.expect_transition()
            .once()
            .withf(|id, _, from, _, _| id.0 == "ssh2" && *from == WorkerStatus::Starting)
            .returning(|_, _, _, _, _| Ok(true));
        let done = exec(true, repo, Some("ssh2")).await.unwrap();
        assert_eq!(ids(done), ["ssh2"]);
    }

    #[tokio::test]
    async fn a_slot_that_changed_meanwhile_is_not_reported_freed() {
        let mut repo = table();
        repo.expect_transition()
            .returning(|_, _, _, _, _| Ok(false));
        assert!(exec(true, repo, None).await.unwrap().freed.is_empty());
    }

    #[tokio::test]
    async fn a_slot_of_another_platform_is_refused() {
        let result = exec(true, table(), Some("dash1")).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn only_the_owner_may() {
        let result = exec(false, MockWorkerRepository::new(), None).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

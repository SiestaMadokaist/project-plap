use domain::{ctx::Context, errors::DomainError, worker::WorkerStatus};
use dto::resources::workers::{ResetWorkerPayload, ResetWorkerResponse};
use pkg::{trait_repos, types::time::Timestamp};

use super::assert_owner;
use crate::application::ports::{
    repository::container::{HasUser, HasWorker},
    repository::worker::WorkerRepository,
    usecase::UsecaseAPI,
};

trait_repos!(ResetWorkerRepos, HasUser, HasWorker);

/// `POST /hq/workers/reset`: the owner only. Frees one slot, or every held one. It stops
/// no machine: an initialised one goes on billing, with a token that is now refused.
pub struct ResetWorkerSvc<'a, R: ResetWorkerRepos> {
    repos: &'a R,
    ctx: &'a Context,
    payload: ResetWorkerPayload,
    now: Timestamp,
}

impl<'a, R: ResetWorkerRepos> ResetWorkerSvc<'a, R> {
    pub fn new(
        repos: &'a R,
        ctx: &'a Context,
        payload: ResetWorkerPayload,
        now: Timestamp,
    ) -> Self {
        Self {
            repos,
            ctx,
            payload,
            now,
        }
    }
}

impl<R: ResetWorkerRepos> UsecaseAPI<ResetWorkerResponse> for ResetWorkerSvc<'_, R> {
    async fn exec(&self) -> Result<ResetWorkerResponse, DomainError> {
        assert_owner(self.repos, self.ctx).await?;
        let repo = self.repos.worker();
        let mut slots = repo.list().await?;
        if let Some(worker) = &self.payload.worker {
            slots.retain(|slot| slot.id == *worker);
            if slots.is_empty() {
                return Err(DomainError::ValidationError(format!(
                    "{worker} is not an slot"
                )));
            }
        }
        let mut freed = Vec::new();
        for slot in slots {
            if slot.status == WorkerStatus::Terminated {
                continue;
            }
            let done = repo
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
        Ok(ResetWorkerResponse { freed })
    }
}

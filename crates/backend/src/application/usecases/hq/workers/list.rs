use domain::{
    ctx::Context,
    errors::DomainError,
    worker::{Worker, WorkerStatus},
};
use dto::resources::workers::ListWorkerResponse;
use dto::resources::workers::WorkerSlot;
use pkg::trait_repos;
use pkg::types::time::Timestamp;

use super::assert_owner;
use crate::application::ports::{
    repository::container::{HasUser, HasWorker},
    repository::worker::WorkerRepository,
    usecase::UsecaseAPI,
};

trait_repos!(ListWorkerRepos, HasUser, HasWorker);

/// `POST /hq/workers/list`: the owner only. Every slot, sorted by id. A free one shows no
/// machine, whatever its row still records.
pub struct ListWorkerSvc<'a, R: ListWorkerRepos> {
    repos: &'a R,
    ctx: &'a Context,
}

impl<'a, R: ListWorkerRepos> ListWorkerSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context) -> Self {
        Self { repos, ctx }
    }
}

impl<R: ListWorkerRepos> UsecaseAPI<ListWorkerResponse> for ListWorkerSvc<'_, R> {
    async fn exec(&self) -> Result<ListWorkerResponse, DomainError> {
        assert_owner(self.repos, self.ctx).await?;
        let rows = self.repos.worker().list().await?;
        Ok(ListWorkerResponse {
            slots: rows.into_iter().map(shown).collect(),
        })
    }
}

/// A row as it is shown: a free one shows no machine.
fn shown(row: Worker) -> WorkerSlot {
    let held = row.status != WorkerStatus::Terminated;
    let lifetime = row.maximum_lifetime();
    WorkerSlot {
        expires_at: held.then(|| Timestamp(row.spawned_at.0.saturating_add(lifetime.0))),
        last_activity: row.last_activity.filter(|_| held),
        vendor: row.vendor.filter(|_| held),
        instance_id: row.instance_id.filter(|_| held),
        worker: row.id,
        engine: row.engine,
        status: row.status,
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        commands::ssh::SshProvider,
        worker::{Engine, WorkerInstanceId},
    };
    use pkg::{auth::claims::WorkerId, types::unit::Generation};

    use super::*;

    #[test]
    fn a_free_slot_shows_no_machine() {
        let mut row = Worker {
            id: WorkerId("slot-1".into()),
            engine: Engine::B6000,
            status: WorkerStatus::Terminated,
            generation: Generation(3),
            status_since: Timestamp(0),
            spawned_at: Timestamp(100),
            last_activity: Some(Timestamp(200)),
            attribution_ttl: None,
            maximum_lifetime: Some(pkg::types::time::Second(50)),
            inactivity_tolerance: None,
            vendor: Some(SshProvider("rackloom".into())),
            instance_id: Some(WorkerInstanceId("box".into())),
        };
        let free = shown(row.clone());
        assert!(free.vendor.is_none() && free.instance_id.is_none());
        assert!(free.expires_at.is_none() && free.last_activity.is_none());

        row.status = WorkerStatus::Active;
        let held = shown(row);
        assert_eq!(held.expires_at, Some(Timestamp(150)));
        assert_eq!(held.last_activity, Some(Timestamp(200)));
    }
}

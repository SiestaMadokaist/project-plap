use domain::{ctx::Context, errors::DomainError};
use dto::resources::uploads::{PresignUploadPayload, PresignUploadResponse};
use pkg::{
    auth::claims::Username,
    macros::{trait_clients, trait_repos},
    types::time::{Timestamp, TimestampMS},
};

use super::presign::presign_for;
use crate::application::ports::{
    clients::container::HasOutputStorage,
    repository::{container::HasWorker, worker::WorkerRepository},
    usecase::UsecaseAPI,
};

/// the folder of every worker's own uploads: `worker/<slot>/...`
pub const WORKER_FOLDER: &str = "worker";

trait_repos!(PresignWorkerRepos, HasWorker);
trait_clients!(PresignWorkerClients, HasOutputStorage);

/// `POST /hq/upload/presign/worker`: a worker's upload of its **own** file, one made for no user
/// (by hand in the ComfyUI interface, or past its proof). A worker route: only `ctx.worker()`.
///
/// # Where it goes
///
/// `worker/<slot>/<date>/<folder>/<timestamp ms>-<random>.<extension>`: `PresignUploadSvc`'s
/// layout under `worker/<slot>` instead of a username. **The slot is the token's**, never the
/// request's. The worker gives only a prefix and a file name; the prefix is refused
/// (`ValidationError`) if it starts with `/` or holds `..`. Same size limit and public ACL as a
/// user's upload.
///
/// `worker` is a valid `Username`: no user may be given that name, or they would see this folder.
///
/// It is the worker at work, so `touch_activity` (best effort), as in `PresignAttributedSvc`:
/// without it a machine busy with its own files looks idle and is reaped.
pub struct PresignWorkerSvc<'a, R: PresignWorkerRepos, C: PresignWorkerClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: PresignUploadPayload,
    now: TimestampMS,
}

impl<'a, R: PresignWorkerRepos, C: PresignWorkerClients> PresignWorkerSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: PresignUploadPayload,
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

impl<R: PresignWorkerRepos, C: PresignWorkerClients> UsecaseAPI<PresignUploadResponse>
    for PresignWorkerSvc<'_, R, C>
{
    async fn exec(&self) -> Result<PresignUploadResponse, DomainError> {
        let id = self.ctx.worker().ok_or(DomainError::NotAllowed(
            "only a worker has a folder of its own".into(),
        ))?;
        let prefix = &self.payload.prefix.0;
        if prefix.starts_with('/') || prefix.contains("..") {
            return Err(DomainError::ValidationError(
                "the prefix must stay inside the worker's folder".into(),
            ));
        }
        let at = Timestamp(self.now.0 / 1_000);
        if let Err(e) = self.repos.worker().touch_activity(id, at).await {
            tracing::warn!("worker {}: its activity was not recorded: {e}", id.0);
        }
        // not a user's name (it has a `/`): only the folder the path is made under
        let folder = Username(format!("{WORKER_FOLDER}/{}", id.0));
        presign_for(self.clients, &folder, self.now, &self.payload).await
    }
}

#[cfg(test)]
mod tests {
    use domain::storage::StoragePrefix;
    use pkg::{
        auth::claims::{AuthClaims, WorkerClaims, WorkerId},
        id::{TraceFlag, TraceId},
        types::unit::Generation,
    };

    use super::*;
    use crate::application::ports::{
        clients::storage::{MockStorageClient, PresignedPut},
        repository::worker::{MockWorkerRepository, WorkerError},
    };

    /// 2026-11-30T00:00:00Z
    const NOW: TimestampMS = TimestampMS(1_795_996_800_000);

    struct Clients(MockStorageClient);

    impl HasOutputStorage for Clients {
        type OutputStorage = MockStorageClient;
        fn output_storage(&self) -> &Self::OutputStorage {
            &self.0
        }
    }

    struct Repos(MockWorkerRepository);

    impl HasWorker for Repos {
        type Worker = MockWorkerRepository;
        fn worker(&self) -> &Self::Worker {
            &self.0
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn worker() -> Context {
        let claims = WorkerClaims {
            worker: WorkerId("dash1".into()),
            generation: Generation(1),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::for_worker(claims, trace_id())
    }

    /// marked active `times` times
    fn touched(times: usize) -> Repos {
        let mut repo = MockWorkerRepository::new();
        repo.expect_touch_activity()
            .withf(|id, at| id.0 == "dash1" && at.0 == NOW.0 / 1_000)
            .times(times)
            .returning(|_, _| Ok(()));
        Repos(repo)
    }

    fn storage_that_signs() -> MockStorageClient {
        let mut storage = MockStorageClient::new();
        storage
            .expect_presigned_put()
            .withf(|path, _, _| path.0.starts_with("worker/dash1/2026-11-30/image/"))
            .once()
            .returning(|_, _, _| {
                Ok(PresignedPut {
                    url: "signed".into(),
                    headers: vec![("x-amz-acl".into(), "public-read".into())],
                })
            });
        storage
            .expect_public_url()
            .returning(|path| format!("https://cdn/{path}"));
        storage
    }

    async fn exec(
        repos: Repos,
        storage: MockStorageClient,
        ctx: &Context,
        prefix: &str,
    ) -> Result<PresignUploadResponse, DomainError> {
        let payload = PresignUploadPayload {
            size: 1_000,
            prefix: StoragePrefix(prefix.into()),
            filename: "a.png".to_string().try_into().unwrap(),
        };
        PresignWorkerSvc::new(&repos, &Clients(storage), ctx, payload, NOW)
            .exec()
            .await
    }

    #[tokio::test]
    async fn it_goes_to_the_folder_of_the_tokens_slot_and_counts_as_activity(
    ) -> Result<(), DomainError> {
        let signed = exec(touched(1), storage_that_signs(), &worker(), "outputs").await?;
        assert!(signed.path.0.starts_with("worker/dash1/2026-11-30/image/"));
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_touch_does_not_fail_the_upload() {
        let mut repo = MockWorkerRepository::new();
        repo.expect_touch_activity()
            .once()
            .returning(|id, _| Err(WorkerError::NotFound(id.clone())));
        let result = exec(Repos(repo), storage_that_signs(), &worker(), "outputs").await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn a_prefix_that_leaves_the_folder_is_refused() {
        for prefix in ["/outputs", "../alice", "a/../../b"] {
            let result = exec(touched(0), MockStorageClient::new(), &worker(), prefix).await;
            assert!(matches!(result, Err(DomainError::ValidationError(_))));
        }
    }

    #[tokio::test]
    async fn only_a_worker_has_a_folder() {
        let claims = AuthClaims {
            username: Username("dash1".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        for ctx in [Context::new(claims, trace_id()), Context::guest(trace_id())] {
            let result = exec(touched(0), MockStorageClient::new(), &ctx, "outputs").await;
            assert!(matches!(result, Err(DomainError::NotAllowed(_))));
        }
    }
}

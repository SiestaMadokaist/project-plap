use std::time::Duration;

use domain::{ctx::Context, errors::DomainError, worker::Worker};
use dto::resources::uploads::{
    PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse,
};
use pkg::{
    auth::attribution::Attribution,
    macros::{trait_clients, trait_repos},
    types::time::{Timestamp, TimestampMS},
};

use super::presign::presign_for;
use crate::application::ports::{
    clients::{
        attribution::AttributionSigner,
        container::{HasAttributionSigner, HasOutputStorage},
    },
    repository::{container::HasWorker, worker::WorkerRepository},
    usecase::UsecaseAPI,
};

/// How far ahead of the api's clock a proof may be.
const CLOCK_SKEW: Duration = Duration::from_secs(30);

trait_repos!(PresignAttributedRepos, HasWorker);
trait_clients!(
    PresignAttributedClients,
    HasOutputStorage,
    HasAttributionSigner
);

/// `PresignUploadSvc` for a file that was made for someone else: the worker that found it
/// gives the proof from its name, and when the api made it, and the upload goes to the folder
/// of the user that proof names.
///
/// Only a worker may, one that came in with its slot's token (`ctx.worker()`), and no user: how
/// long after the api made a proof it still takes it is that slot's own `attribution_ttl`, so a
/// machine we trust more can sit on a file for longer.
///
/// An upload with a good proof is the worker at work: its `last_activity` is set, which is what
/// keeps the reaper from ending it for being quiet. Best effort: a failed touch is logged and the
/// url is still signed.
pub struct PresignAttributedSvc<'a, R: PresignAttributedRepos, C: PresignAttributedClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: PresignAttributedPayload,
    now: TimestampMS,
}

impl<'a, R: PresignAttributedRepos, C: PresignAttributedClients> PresignAttributedSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: PresignAttributedPayload,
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

    /// Made by the api, and not too old or too new. Both refusals are `ValidationError`s: the
    /// worker sends the file to its own folder when it gets one.
    fn assert_attributed(&self, worker: &Worker) -> Result<(), DomainError> {
        let attribution = Attribution {
            username: self.payload.username.clone(),
            issued_at: self.payload.issued_at,
            mac: self.payload.signature.clone(),
        };
        if !self.clients.attribution_signer().verify(&attribution) {
            return Err(DomainError::ValidationError(
                "the attribution is not valid".into(),
            ));
        }
        let now = Timestamp(self.now.0 / 1_000);
        let age = now.0 - self.payload.issued_at.0;
        let ttl = Duration::from_secs(worker.attribution_ttl().0.max(0) as u64);
        if age > ttl.as_secs() as i64 {
            return Err(DomainError::ValidationError(
                "the attribution has expired".into(),
            ));
        }
        if age < -(CLOCK_SKEW.as_secs() as i64) {
            return Err(DomainError::ValidationError(
                "the attribution is from the future".into(),
            ));
        }
        Ok(())
    }
}

impl<R: PresignAttributedRepos, C: PresignAttributedClients> UsecaseAPI<PresignUploadResponse>
    for PresignAttributedSvc<'_, R, C>
{
    async fn exec(&self) -> Result<PresignUploadResponse, DomainError> {
        let id = self.ctx.worker().ok_or(DomainError::NotAllowed(
            "only a worker can upload for someone else".into(),
        ))?;
        let worker = self.repos.worker().get(id).await?;
        self.assert_attributed(&worker)?;
        let at = Timestamp(self.now.0 / 1_000);
        if let Err(e) = self.repos.worker().touch_activity(id, at).await {
            tracing::warn!("worker {}: its activity was not recorded: {e}", id.0);
        }
        let upload = PresignUploadPayload {
            size: self.payload.size,
            filename: self.payload.filename.clone(),
            prefix: self.payload.prefix.clone(),
        };
        presign_for(self.clients, &self.payload.username, self.now, &upload).await
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        storage::StoragePrefix,
        worker::{Engine, WorkerStatus},
    };
    use pkg::{
        auth::claims::{AuthClaims, Username, WorkerClaims, WorkerId},
        id::{TraceFlag, TraceId},
        types::{time::Second, unit::Generation},
    };

    use super::*;
    use crate::{
        application::ports::{
            clients::storage::{MockStorageClient, PresignedPut},
            repository::worker::MockWorkerRepository,
        },
        infras::attribution::HmacAttribution,
    };

    /// 2026-11-30T00:00:00Z
    const NOW: TimestampMS = TimestampMS(1_795_996_800_000);

    struct Clients {
        storage: MockStorageClient,
        signer: HmacAttribution,
    }

    impl HasOutputStorage for Clients {
        type OutputStorage = MockStorageClient;
        fn output_storage(&self) -> &Self::OutputStorage {
            &self.storage
        }
    }

    impl HasAttributionSigner for Clients {
        type Signer = HmacAttribution;
        fn attribution_signer(&self) -> &Self::Signer {
            &self.signer
        }
    }

    fn signer() -> HmacAttribution {
        HmacAttribution::new("a-secret-of-some-length").unwrap()
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    /// the worker, let in by its token
    fn worker() -> Context {
        let claims = WorkerClaims {
            worker: WorkerId("dash-worker".into()),
            generation: Generation(1),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::for_worker(claims, trace_id())
    }

    /// a user's login
    fn user() -> Context {
        let claims = AuthClaims {
            username: Username("dash-worker".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    fn payload(issued_at: i64, signature: String) -> PresignAttributedPayload {
        PresignAttributedPayload {
            username: Username("alice".into()),
            issued_at: Timestamp(issued_at),
            signature,
            size: 1_000,
            filename: "clip.mp4".to_string().try_into().unwrap(),
            prefix: StoragePrefix("video".into()),
        }
    }

    fn now_secs() -> i64 {
        NOW.0 / 1_000
    }

    /// a proof alice got `ago` seconds before NOW
    fn proof(ago: i64) -> PresignAttributedPayload {
        let issued_at = now_secs() - ago;
        let mac = signer()
            .sign(&Username("alice".into()), Timestamp(issued_at))
            .mac;
        payload(issued_at, mac)
    }

    struct Repos(MockWorkerRepository);

    impl HasWorker for Repos {
        type Worker = MockWorkerRepository;
        fn worker(&self) -> &Self::Worker {
            &self.0
        }
    }

    /// `dash-worker`'s slot, with the expiry it is given (none: the default), to be marked as
    /// active `touches` times
    fn slot(ttl: Option<i64>, touches: usize) -> Repos {
        let mut repo = MockWorkerRepository::new();
        repo.expect_get()
            .withf(|id| id.0 == "dash-worker")
            .returning(move |id| {
                Ok(Worker {
                    id: id.clone(),
                    engine: Engine::Rtx4090,
                    vendor: None,
                    status: WorkerStatus::Active,
                    generation: Generation(1),
                    status_since: Timestamp(1),
                    spawned_at: Timestamp(1),
                    attribution_ttl: ttl.map(Second),
                    maximum_lifetime: None,
                    inactivity_tolerance: None,
                    last_activity: None,
                    instance_id: None,
                })
            });
        repo.expect_touch_activity()
            .withf(|id, at| id.0 == "dash-worker" && at.0 == NOW.0 / 1_000)
            .times(touches)
            .returning(|_, _| Ok(()));
        Repos(repo)
    }

    async fn exec_as(
        repos: Repos,
        storage: MockStorageClient,
        ctx: &Context,
        payload: PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        let clients = Clients {
            storage,
            signer: signer(),
        };
        PresignAttributedSvc::new(&repos, &clients, ctx, payload, NOW)
            .exec()
            .await
    }

    /// by a worker with the default expiry (5 minutes), whose proof is good: so it is marked active
    async fn exec(
        storage: MockStorageClient,
        ctx: &Context,
        payload: PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        exec_as(slot(None, 1), storage, ctx, payload).await
    }

    fn storage_that_signs() -> MockStorageClient {
        let mut storage = MockStorageClient::new();
        storage
            .expect_presigned_put()
            .withf(|path, size, _| {
                // alice's folder, not the worker's
                path.0.starts_with("alice/2026-11-30/video/")
                    && path.0.ends_with(".mp4")
                    && *size == 1_000
            })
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

    #[tokio::test]
    async fn a_valid_proof_stores_into_the_folder_of_the_user_it_names() -> Result<(), DomainError>
    {
        let signed = exec(storage_that_signs(), &worker(), proof(10)).await?;
        assert!(signed.path.0.starts_with("alice/2026-11-30/video/"));
        assert_eq!(signed.headers["x-amz-acl"], "public-read");
        Ok(())
    }

    #[tokio::test]
    async fn the_edges_of_the_window_are_inside_it() -> Result<(), DomainError> {
        // exactly as old as allowed, and a little ahead of the clock
        exec(storage_that_signs(), &worker(), proof(300)).await?;
        exec(storage_that_signs(), &worker(), proof(-30)).await?;
        Ok(())
    }

    async fn refused(payload: PresignAttributedPayload) -> bool {
        // a storage without expectations panics if anything gets signed
        let repos = slot(None, 0);
        let result = exec_as(repos, MockStorageClient::new(), &worker(), payload).await;
        matches!(result, Err(DomainError::ValidationError(_)))
    }

    #[tokio::test]
    async fn an_expired_or_early_proof_is_refused() {
        assert!(refused(proof(301)).await);
        assert!(refused(proof(3_600)).await);
        assert!(refused(proof(-31)).await);
    }

    #[tokio::test]
    async fn a_proof_that_was_not_made_by_the_api_is_refused() {
        // the right shape, the wrong mac
        assert!(refused(payload(now_secs(), "ab".repeat(32))).await);
        assert!(refused(payload(now_secs(), String::new())).await);
        // someone else's proof, claimed for alice
        let bob = signer().sign(&Username("bob".into()), Timestamp(now_secs()));
        assert!(refused(payload(now_secs(), bob.mac)).await);
        // alice's proof, with another time
        let mut moved = proof(10);
        moved.issued_at = Timestamp(now_secs() - 5);
        assert!(refused(moved).await);
    }

    #[tokio::test]
    async fn a_guest_cannot_use_it() {
        let guest = Context::guest(trace_id());
        let repos = Repos(MockWorkerRepository::new());
        let result = exec_as(repos, MockStorageClient::new(), &guest, proof(10)).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn a_user_may_not_upload_for_someone_else() {
        // a perfectly good proof, from a login that is not a worker's token
        let repos = Repos(MockWorkerRepository::new());
        let result = exec_as(repos, MockStorageClient::new(), &user(), proof(10)).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn each_worker_is_taken_for_as_long_as_its_own_expiry() -> Result<(), DomainError> {
        // an hour, for a worker of ours: a file that waited 40 minutes is still taken
        let trusted = slot(Some(3_600), 1);
        exec_as(trusted, storage_that_signs(), &worker(), proof(40 * 60)).await?;
        let trusted = slot(Some(3_600), 1);
        exec_as(trusted, storage_that_signs(), &worker(), proof(3_600)).await?;
        let trusted = slot(Some(3_600), 0);
        let late = exec_as(trusted, MockStorageClient::new(), &worker(), proof(3_601)).await;
        assert!(matches!(late, Err(DomainError::ValidationError(_))));
        // the same file, from a worker with 5 minutes
        let careful = slot(Some(300), 0);
        let result = exec_as(careful, MockStorageClient::new(), &worker(), proof(40 * 60)).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
        Ok(())
    }

    #[tokio::test]
    async fn the_size_limits_still_apply() {
        let mut big = proof(10);
        big.size = 21 * 1024 * 1024;
        let result = exec(MockStorageClient::new(), &worker(), big).await;
        assert!(matches!(result, Err(DomainError::TransferTooLarge { .. })));
    }
}

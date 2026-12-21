use domain::{ctx::Context, errors::DomainError};
use dto::resources::uploads::{PresignUploadPayload, PresignUploadResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::TimestampMS,
};

use crate::application::ports::{
    clients::container::HasOutputStorage, repository::container::HasWorker, usecase::UsecaseAPI,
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
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    clients: &'a C,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: PresignUploadPayload,
    #[allow(dead_code)]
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
        todo!("presign worker: worker/<slot from the token>/..., touch activity")
    }
}

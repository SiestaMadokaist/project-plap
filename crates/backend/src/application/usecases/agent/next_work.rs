use domain::{ctx::Context, errors::DomainError};
use dto::resources::work::NextWorkResponse;
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::TimestampMS,
};

use crate::application::ports::{
    clients::container::HasModelResolver,
    repository::container::{HasAgentCommand, HasWorker},
    usecase::UsecaseAPI,
};

trait_repos!(NextWorkRepos, HasWorker, HasAgentCommand);
trait_clients!(NextWorkClients, HasModelResolver);

/// `POST /hq/work/next`, a worker route: only `ctx.worker()`.
///
/// It looks through the commands in progress for `pick_download`'s, re-reads it (the index behind
/// `by_stage` lags, so one already finished can still be listed), and resolves it **now**, so the
/// url is fresh however long the command waited.
///
/// Nothing is written to the command: it stays in progress until `finish`, and is handed out again
/// to anyone who asks. That is what makes a box dying mid-download harmless.
///
/// A version civitai does not have (`NotFound`) fails that command and looks further, so it can't
/// block the queue. Any other error is returned, and the worker asks again later.
///
/// `touch_activity` (best effort) **only when there is a job**: the poll alone must not keep an
/// idle box alive. A worker asks again while downloading for the same reason, or a long download
/// looks idle and the box is reaped.
///
/// PARKED(single-worker): no lease. And `worker-trusted` reads the same queue directly: while it
/// runs it takes these downloads first.
#[allow(dead_code)] // skeleton: nothing reads the fields yet
pub struct NextWorkSvc<'a, R: NextWorkRepos, C: NextWorkClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    now: TimestampMS,
}

impl<'a, R: NextWorkRepos, C: NextWorkClients> NextWorkSvc<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, ctx: &'a Context, now: TimestampMS) -> Self {
        Self {
            repos,
            clients,
            ctx,
            now,
        }
    }
}

impl<R: NextWorkRepos, C: NextWorkClients> UsecaseAPI<NextWorkResponse> for NextWorkSvc<'_, R, C> {
    async fn exec(&self) -> Result<NextWorkResponse, DomainError> {
        todo!("work: pick_download, re-read, resolve, TransferJob with box_filename")
    }
}

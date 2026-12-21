use domain::{ctx::Context, errors::DomainError};
use dto::resources::work::{FinishWorkPayload, FinishWorkResponse};
use pkg::{macros::trait_repos, types::time::TimestampMS};

use crate::application::ports::{
    repository::container::{HasAgentCommand, HasWorker},
    usecase::UsecaseAPI,
};

trait_repos!(FinishWorkRepos, HasWorker, HasAgentCommand);

/// `POST /hq/work/finish`, a worker route: only `ctx.worker()`.
///
/// No error: the command's progress is completed. With one: it is failed, with that text.
///
/// Idempotent: a command that is no longer in progress (finished already, cancelled, gone) is left
/// as it is and the answer is still success, so a worker can simply send it again.
///
/// Only a network command can be finished here; a worker must not be able to complete somebody's
/// inference.
#[allow(dead_code)] // skeleton: nothing reads the fields yet
pub struct FinishWorkSvc<'a, R: FinishWorkRepos> {
    repos: &'a R,
    ctx: &'a Context,
    payload: FinishWorkPayload,
    now: TimestampMS,
}

impl<'a, R: FinishWorkRepos> FinishWorkSvc<'a, R> {
    pub fn new(
        repos: &'a R,
        ctx: &'a Context,
        payload: FinishWorkPayload,
        now: TimestampMS,
    ) -> Self {
        Self {
            repos,
            ctx,
            payload,
            now,
        }
    }
}

impl<R: FinishWorkRepos> UsecaseAPI<FinishWorkResponse> for FinishWorkSvc<'_, R> {
    async fn exec(&self) -> Result<FinishWorkResponse, DomainError> {
        todo!("work: complete or fail the network command, touch_activity")
    }
}

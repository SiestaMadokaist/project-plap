use domain::{ctx::Context, errors::DomainError};
use dto::resources::dash::{RenewDashPayload, RenewDashResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::container::{HasDash, HasRemoteShell, HasWorkerTokenIssuer},
    repository::container::{HasUser, HasWorker},
    usecase::UsecaseAPI,
};

trait_repos!(RenewDashRepos, HasUser, HasWorker);
trait_clients!(
    RenewDashClients,
    HasDash,
    HasRemoteShell,
    HasWorkerTokenIssuer
);

/// `POST /hq/compute/dash/renew`: gives a machine that is set up a full lifetime and a new token,
/// without installing anything.
///
/// # What it does, in this order (the order is the design)
///
/// 1. The owner only, and `is_plain_instance_id`.
/// 2. `held_slot(worker().list_by_platform(Dash), Dash, instance)`. `None` is `Prerequisite`
///    (init it). Nothing is ever claimed or released here.
/// 3. `dash().ssh_endpoint(instance)`, which must be reachable, then `remote_shell().run(..)` of
///    `true`: a machine that can't be logged into fails before anything is written.
/// 4. `worker().renew_generation(id, generation, now)`. `None` is `Conflict` (it changed: ask again).
/// 5. `token_lifetime` of the new row (a full one), `worker_token_issuer().issue(..)` for its
///    generation.
/// 6. `remote_shell().run(instance, endpoint, renew_command(), the token)`.
///
/// # Failure policy
///
/// A failure in 5 or 6 leaves the generation moved: the machine's token is refused until another
/// renew gets through. It is not undone. Repeating is safe, each one is a new generation.
///
/// Our clock only: if dash ends a rental by itself, this does not move that (unknown). The reaper
/// may end a machine it read just before the write.
pub struct RenewDashSvc<'a, R: RenewDashRepos, C: RenewDashClients> {
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    clients: &'a C,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: RenewDashPayload,
    #[allow(dead_code)]
    now: Timestamp,
}

impl<'a, R: RenewDashRepos, C: RenewDashClients> RenewDashSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: RenewDashPayload,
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

impl<R: RenewDashRepos, C: RenewDashClients> UsecaseAPI<RenewDashResponse>
    for RenewDashSvc<'_, R, C>
{
    async fn exec(&self) -> Result<RenewDashResponse, DomainError> {
        todo!("renew: dash, the steps on RenewDashSvc")
    }
}

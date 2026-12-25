use domain::{ctx::Context, errors::DomainError};
use dto::resources::dash::{SpawnDashPayload, SpawnDashResponse};
use pkg::macros::{trait_clients, trait_repos};

use crate::application::ports::{
    clients::container::HasDash, repository::container::HasUser, usecase::UsecaseAPI,
};

trait_repos!(SpawnDashRepos, HasUser);
trait_clients!(SpawnDashClients, HasDash);

/// `POST /hq/compute/dash/spawn`: rents a machine on dash. **Only that**: it takes no slot and
/// gives no token, which is `InitWorkerSvc`'s, once the machine is up.
///
/// 1. The owner only (`user().get(..).is_owner`): it costs money.
/// 2. `dash().spawn(..)`, with the caller's name as `DashSpawn::owner`.
///
/// Dash's create call is **untried**, and nothing it returns seen so far can carry a label. Until
/// it is tried this stays unrouted; machines are rented on dash's site.
pub struct SpawnDashSvc<'a, R: SpawnDashRepos, C: SpawnDashClients> {
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    clients: &'a C,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: SpawnDashPayload,
}

impl<'a, R: SpawnDashRepos, C: SpawnDashClients> SpawnDashSvc<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, ctx: &'a Context, payload: SpawnDashPayload) -> Self {
        Self {
            repos,
            clients,
            ctx,
            payload,
        }
    }
}

impl<R: SpawnDashRepos, C: SpawnDashClients> UsecaseAPI<SpawnDashResponse>
    for SpawnDashSvc<'_, R, C>
{
    async fn exec(&self) -> Result<SpawnDashResponse, DomainError> {
        todo!("dash spawn: owner only, create the machine")
    }
}

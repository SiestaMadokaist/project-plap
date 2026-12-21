use domain::{ctx::Context, errors::DomainError};
use dto::resources::workers::{MintWorkerTokenPayload, MintWorkerTokenResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::{Second, TimestampMS},
};

use crate::application::ports::{
    clients::container::HasWorkerTokenIssuer,
    repository::container::{HasUser, HasWorker},
    usecase::UsecaseAPI,
};

/// How long a token made by hand lasts. It is pasted into the machine's env and not renewed; when
/// it expires the api says so on Discord, at the next upload.
pub const LOCAL_TOKEN_LIFETIME: Second = Second(30 * 86_400);

trait_repos!(MintWorkerTokenRepos, HasUser, HasWorker);
trait_clients!(MintWorkerTokenClients, HasWorkerTokenIssuer);

/// `POST /hq/workers/token`: a token for a machine of the owner's that is not spawned
/// (`Platform::Local`), for the generation its slot is at. The api makes it, so the secret that
/// signs tokens (and user sessions) never leaves the api.
///
/// # What it does
///
/// 1. `ctx.auth()`, and `user().get(..).is_owner`: anyone else is `NotAllowed`, and so is a
///    worker's token (it has no `auth`).
/// 2. `worker().get(payload.name)`. No such slot is `NotFound`.
/// 3. **Only `Local`**: any other platform is `NotAllowed`. A spawned machine's token comes from
///    its claim (spawn or startup), and one made here would skip it.
/// 4. `worker_token_issuer().issue(name, generation, LOCAL_TOKEN_LIFETIME)`;
///    `expires_at = now + LOCAL_TOKEN_LIFETIME`.
///
/// It writes nothing: the status of a `Local` slot is not looked at (`Worker::accepts`), and
/// bumping `generation` on the row by hand revokes every token of that slot. The token is never
/// logged.
// PARKED(ledger-mint): the owner signs for a token with their Ledger instead of a login session.
// See `todos/parked.md`.
pub struct MintWorkerTokenSvc<'a, R: MintWorkerTokenRepos, C: MintWorkerTokenClients> {
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    clients: &'a C,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: MintWorkerTokenPayload,
    #[allow(dead_code)]
    now: TimestampMS,
}

impl<'a, R: MintWorkerTokenRepos, C: MintWorkerTokenClients> MintWorkerTokenSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: MintWorkerTokenPayload,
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

impl<R: MintWorkerTokenRepos, C: MintWorkerTokenClients> UsecaseAPI<MintWorkerTokenResponse>
    for MintWorkerTokenSvc<'_, R, C>
{
    async fn exec(&self) -> Result<MintWorkerTokenResponse, DomainError> {
        todo!("mint token: owner only, Local slot only, issue for its generation")
    }
}

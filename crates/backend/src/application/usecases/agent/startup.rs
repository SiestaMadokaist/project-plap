use domain::errors::DomainError;
use dto::resources::startup::{StartupPayload, StartupResponse};
use pkg::macros::{trait_clients, trait_repos};

use crate::application::ports::{
    clients::container::{HasModelStorage, HasStartupTicketVerifier, HasWorkerTokenIssuer},
    repository::container::{HasUser, HasWorker},
    usecase::UsecaseAPI,
};

trait_repos!(StartupRepos, HasUser, HasWorker);
trait_clients!(
    StartupClients,
    HasStartupTicketVerifier,
    HasWorkerTokenIssuer,
    HasModelStorage
);

/// A dash machine asks for its token and its files (`POST /agents/external/startup`, a **public**
/// route: the caller has no session, its credential is the signed ticket in the body).
///
/// The ticket is `{name, iat, signature}`, made on the owner's own machine by `./startup` and
/// handed to the dash machine over ssh. Dash takes no startup script and no custom image, and its
/// machine must never hold a wallet key: so it holds a ticket for a minute, and a token after.
///
/// # What it does, in this order (the order is the design)
///
/// 1. **Fresh.** `ticket_is_fresh(iat, now)`. Cheap, and first: a stale ticket costs nothing more.
/// 2. **Who signed.** `startup_ticket_verifier().signer(name, iat, signature)`, then
///    `user().find(address)`, and the user must be a `Creator`. (Same bar as `/hq/compute/*`: it
///    starts something that costs money.) A wallet that is not a user is the same refusal as a
///    wrong signature.
/// 3. **The slot.** `worker().get(name)`, then `startup_step(&worker)`:
///    - `Claim`: `worker().claim_slot(name, now)`. `Conflict` is lost a race: refused.
///    - `Reissue`: the slot is held, at its generation. Nothing is written yet. This is what makes
///      the call safe to repeat: a failed ssh, or a lost response, is fixed by running `./startup`
///      again, with no respawn and no stuck slot.
/// 4. **The token.** `token_lifetime(&worker, now)` (`None` is refused: the machine's time is up),
///    then `worker_token_issuer().issue(name, generation, lifetime)` for the generation the claim
///    gave, or the row's for a reissue.
/// 5. **The files.** Read `MANIFEST_PATH` from the model storage, parse a `StartupManifest`
///    (a name with a `/` or `..` is refused), and `presigned_get` each path. A manifest that is
///    missing or unreadable fails the call: a machine with a token and nothing to run is worse
///    than a retry.
/// 6. **Say it is up.** `transition(name, generation, Starting, Active, now)`, **last**. `false`
///    is no error (the reaper, or an earlier call, got there first). A crash before it leaves
///    `Starting`, and the next call reissues.
///
/// # Failure policy
///
/// - **Every refusal in 1 to 3 is one `NotAllowed` with one message**, whichever check failed, so a
///   caller learns nothing about which names exist or which part was wrong. The detail goes to the
///   log, never to the response. (A public route that mints credentials.)
/// - It **fails closed**: a repository or storage error is an error, never a pass.
/// - A claim followed by a failure in 4 or 5 gives the slot back
///   (`transition(.., Starting, Terminated, ..)`); if that write fails too the reaper heals it
///   (`Starting` with no machine past the grace is `Terminated`).
/// - Replay: a captured ticket works again until `iat` leaves the window, and gives the same
///   slot at the same generation a token the machine already has: no more than it holds.
///   It can't start a different slot (the name is signed), and can't be re-dated (`iat` is signed).
///
/// # What it does not do
///
/// It does not launch or find a machine: dash's API is not wired (`DashClient` is `todo!`), and
/// the machine is rented by hand. So nothing ties a slot to a dash instance yet: the 3 hour token
/// is the only thing that ends it unless the owner terminates it (see `todos/feats/dash-startup.md`).
///
/// The token is a secret: never logged, never in an error (`StartupResponse` has no `Debug`).
pub struct StartupSvc<'a, R: StartupRepos, C: StartupClients> {
    // skeleton: nothing reads them until exec is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    clients: &'a C,
    #[allow(dead_code)]
    payload: StartupPayload,
}

impl<'a, R: StartupRepos, C: StartupClients> StartupSvc<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, payload: StartupPayload) -> Self {
        Self {
            repos,
            clients,
            payload,
        }
    }
}

impl<R: StartupRepos, C: StartupClients> UsecaseAPI<StartupResponse> for StartupSvc<'_, R, C> {
    async fn exec(&self) -> Result<StartupResponse, DomainError> {
        todo!("startup: the six steps in the struct's doc, in that order")
    }
}

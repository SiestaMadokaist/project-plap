use std::time::Duration;

use domain::{
    errors::DomainError,
    worker::gate::{worker_refusal, WorkerRefusal},
};
use pkg::{
    auth::claims::{WorkerClaims, JWT},
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::{
        container::{HasNotification, HasWorkerTokenValidator},
        notification::NotificationClient,
        worker_token::WorkerTokenValidator,
    },
    repository::{container::HasWorker, worker::WorkerRepository},
};

/// how long a refused request waits for the owner to be told: well under the api's own timeout
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(2);

trait_repos!(WorkerAuthRepos, HasWorker);
trait_clients!(WorkerAuthClients, HasWorkerTokenValidator, HasNotification);

/// The gate of a **worker route** (today only `presign_attributed`): a worker's token in, its
/// claims out, or one refusal. Not a `UsecaseAPI`: it answers the middleware, not a route (as
/// `hq::compute::assert_creator` does), so it has no DTO.
///
/// # What it does
///
/// 1. `worker_token_validator().validate(token)`. Good: go to 3.
/// 2. Bad. `read_expired(token)`: `Some(claims)` is **one of ours that ran out** (the machine's time
///    is up and it is still calling): go to 4 with `Expired`. `None` is anything else (garbage, a
///    user's token, another secret): refuse, **say nothing to anyone** (the internet can send it).
/// 3. `worker().get(claims.worker)`, then `worker_refusal(&claims, &slot, now)`. `None`: return the
///    claims. `Some(reason)`: go to 4.
/// 4. **Tell the owner**: `notification().notify(..)` with the worker, its generation, the reason
///    (`WorkerRefusal`), and how long ago `exp` was. Then refuse.
///
/// # Failure policy
///
/// - **Every refusal is the same `NotAllowed`**, whatever the reason: the caller learns nothing
///   about which part was wrong. The reason goes to Discord and the log, never to the response.
/// - **The report is best-effort and bounded**: a failed or slow `notify` is logged and the call
///   still refuses (as `ReapSvc` does with its report). It must not hold the request long.
/// - Only a token that decodes as ours is reported, so a stranger can't fill the channel. A real
///   machine that keeps calling can: the uploader stops itself on this refusal
///   (`TOKEN_REFUSED_EXIT`, with `stop_exit_codes` in its pm2 file), which is what keeps it to one
///   report per machine. There is no dedupe on the api's side: it has no place to keep one.
/// - A slot that can't be read (`worker().get` fails) is an error, not a pass, and is not reported
///   as the worker's fault: it is the api's.
/// - The worker never holds the webhook: the api tells, the worker is told only "no".
///
/// The token is a secret: never logged, never in the report, never in an error.
pub struct WorkerAuth<'a, R: WorkerAuthRepos, C: WorkerAuthClients> {
    repos: &'a R,
    clients: &'a C,
    token: JWT,
    /// the clock, from the caller: the usecase reads none, so a test can set it
    now: Timestamp,
}

impl<'a, R: WorkerAuthRepos, C: WorkerAuthClients> WorkerAuth<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, token: JWT, now: Timestamp) -> Self {
        Self {
            repos,
            clients,
            token,
            now,
        }
    }

    /// The claims of a token that opens its slot right now.
    pub async fn authorize(&self) -> Result<WorkerClaims, DomainError> {
        let validator = self.clients.worker_token_validator();
        let claims = match validator.validate(&self.token) {
            Ok(claims) => claims,
            Err(_) => {
                return match validator.read_expired(&self.token) {
                    Some(claims) => self.refuse(&claims, WorkerRefusal::Expired).await,
                    // not one of ours: nobody is told, the internet can send it
                    None => Err(refusal()),
                };
            }
        };
        let slot = self
            .repos
            .worker()
            .get(&claims.worker)
            .await
            .map_err(DomainError::from)?;
        match worker_refusal(&claims, &slot, self.now) {
            None => Ok(claims),
            Some(reason) => self.refuse(&claims, reason).await,
        }
    }

    /// Tells the owner, best effort, then refuses.
    async fn refuse(
        &self,
        claims: &WorkerClaims,
        reason: WorkerRefusal,
    ) -> Result<WorkerClaims, DomainError> {
        let age = self.now.0 - claims.exp.0;
        let exp = if age >= 0 {
            format!("expired {age}s ago")
        } else {
            format!("expires in {}s", -age)
        };
        let message = format!(
            "worker gate: refused a token of worker {} (generation {}): {reason:?}, {exp}",
            claims.worker.0, claims.generation.0
        );
        tracing::warn!("{message}");
        let notification = self.clients.notification();
        match tokio::time::timeout(NOTIFY_TIMEOUT, notification.notify(&message)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!("worker gate: the owner was not told: {e}"),
            Err(_) => tracing::warn!("worker gate: the owner was not told: timed out"),
        }
        Err(refusal())
    }
}

/// the one answer to every refused token: the caller learns nothing about why
fn refusal() -> DomainError {
    DomainError::NotAllowed("worker token".into())
}

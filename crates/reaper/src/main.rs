// skeleton: the whole binary is unused until `main` is written
#![allow(dead_code)]

use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use backend::{
    application::{ports::usecase::UsecaseAPI, usecases::reaper::reap::ReapSvc},
    trace_id,
};
use domain::{ctx::Context, worker::Platform};
use dto::resources::reaper::ReapPayload;
use lambda_runtime::{run, service_fn, Error, LambdaEvent};
use pkg::types::time::Timestamp;
use serde::Deserialize;

mod bootstrap;
mod env;

use bootstrap::{client::ReaperClients, repo::ReaperRepos};
use env::ReaperEnv;

/// What EventBridge sends. Two schedules, one per platform, five minutes apart:
/// `cron(0/10 * * * ? *)` with `{"platform":"ec2"}` and `cron(5/10 * * * ? *)` with
/// `{"platform":"dash"}`.
#[derive(Deserialize)]
struct ReaperEvent {
    platform: Platform,
}

/// `local` is not scheduled and, if it came, is refused by the usecase.
///
/// Picks the adapter for `event.platform`, takes the deadline from `event.context.deadline` (the
/// lambda's timeout is the only total there is), runs `ReapSvc`, and flushes sentry before it returns:
/// the lambda can be frozen the moment it does, and buffered events would be lost. This `match`
/// is the one place the list of platforms is written down.
async fn handler(
    repos: Arc<ReaperRepos>,
    clients: &ReaperClients,
    event: LambdaEvent<ReaperEvent>,
) -> Result<(), Error> {
    let platform = event.payload.platform;
    let deadline = deadline_of(event.context.deadline);
    let ctx = Context::guest(trace_id(None));
    let payload = ReapPayload { platform };
    let (now, budget, grace) = (Timestamp::now(), clients.env.budget(), clients.env.grace());

    let result = match platform {
        Platform::Ec2 => {
            let adapter = clients.ec2();
            ReapSvc::new(
                repos.as_ref(),
                clients,
                &adapter,
                &ctx,
                payload,
                now,
                deadline,
                budget,
                grace,
            )
            .exec()
            .await
        }
        // dash is not run yet
        Platform::Dash => Err(domain::errors::DomainError::Prerequisite(
            "the reaper does not run for dash yet".into(),
        )),
        // its pass (end the slot, tell Discord, stop nothing) is todos/feats/ssh-init.md
        Platform::Ssh => Err(domain::errors::DomainError::Prerequisite(
            "the reaper does not run for ssh yet".into(),
        )),
        Platform::Local => Err(domain::errors::DomainError::ValidationError(
            "the local worker is not reaped".into(),
        )),
    };

    let outcome = match result {
        Ok(response) => {
            tracing::info!(
                "reaper {platform}: {} reaped, {} healed, {} orphans, {} failures",
                response.reaped.len(),
                response.healed.len(),
                response.orphans.len(),
                response.failures.len()
            );
            if !response.failures.is_empty() {
                // the next run tries again; this is for sentry, and is no failure of the lambda
                tracing::error!(
                    "reaper {platform}: could not do {}",
                    response.failures.join(", ")
                );
            }
            Ok(())
        }
        Err(e) => {
            tracing::error!("reaper {platform}: the run failed: {e}");
            Err(e.into())
        }
    };
    // the lambda can be frozen the moment this returns: what sentry has buffered would be lost
    if let Some(client) = sentry::Hub::current().client() {
        client.flush(Some(Duration::from_secs(2)));
    }
    outcome
}

/// the lambda's deadline is a time of day, in ms since the epoch; the run counts in `Instant`s
fn deadline_of(deadline_ms: u64) -> Instant {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Instant::now() + Duration::from_millis(deadline_ms.saturating_sub(now_ms))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    backend::init_env();
    let env = ReaperEnv::from_env();
    let _sentry = backend::init_sentry(env.sentry_dsn.as_deref(), &env.sentry_env);
    backend::init_tracing();

    let config = aws_config::from_env().load().await;

    let repos = ReaperRepos::arc(&config, env.stage());
    let clients = ReaperClients::arc(env);

    run(service_fn(move |event| {
        let r = repos.clone();
        let c = clients.clone();
        async move { handler(r, &c, event).await }
    }))
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_event_is_what_each_schedule_sends() {
        let ec2: ReaperEvent = serde_json::from_str(r#"{"platform":"ec2"}"#).unwrap();
        let dash: ReaperEvent = serde_json::from_str(r#"{"platform":"dash"}"#).unwrap();
        assert_eq!(ec2.platform, Platform::Ec2);
        assert_eq!(dash.platform, Platform::Dash);
    }

    #[test]
    fn an_event_with_no_platform_is_refused() {
        assert!(serde_json::from_str::<ReaperEvent>("{}").is_err());
    }
}

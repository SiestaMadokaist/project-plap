// skeleton: the whole binary is unused until `main` is written
#![allow(dead_code)]

use std::sync::Arc;

use domain::worker::Platform;
use lambda_runtime::{Error, LambdaEvent};
use serde::Deserialize;

mod bootstrap;
mod env;

use bootstrap::{client::ReaperClients, repo::ReaperRepos};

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
    _repos: Arc<ReaperRepos>,
    _clients: &ReaperClients,
    _event: LambdaEvent<ReaperEvent>,
) -> Result<(), Error> {
    todo!("reaper: match platform, build the adapter, ReapSvc::new(..).exec(), sentry flush")
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    todo!("reaper: wire like cron/main.rs: init_env, ReaperEnv, sentry, tracing, aws config, run(service_fn)")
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

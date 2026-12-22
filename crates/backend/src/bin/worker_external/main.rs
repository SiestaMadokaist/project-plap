//! Runs on the GPU machine, which isn't fully trusted: it wires no AWS client and reads no
//! AWS credentials. All it can do, with its worker token, is upload to the urls the api signs and
//! download the models the api hands it.

use std::time::Duration;

use backend::{
    infras::plap::{doorbell::WsDoorbell, worker_uploads::TOKEN_REFUSED_EXIT},
    trigger::{
        output_listener::{NewOutputListener, Stopped},
        workq::WorkQ,
    },
};

mod bootstrap;
mod env;

use bootstrap::client::ExternalClients;
use env::ExternalEnv;

/// how often work is asked for without being rung
const WORK_POLL: Duration = Duration::from_secs(10);

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    backend::init_env();
    let env = ExternalEnv::from_env();
    let sentry = backend::init_sentry(env.sentry_dsn.as_deref(), &env.sentry_env);
    // without it only errors are logged, and the uploads are what this worker is watched by
    if std::env::var_os("RUST_LOG").is_none() {
        std::env::set_var("RUST_LOG", "info");
    }
    backend::init_tracing();
    // make sure no missing env in the build
    tracing::debug!("sanity run: {}", env.sanity_run());
    if env.sanity_run() {
        return Ok(());
    }
    let clients = ExternalClients::new(&env)?;
    let mut output_listener = NewOutputListener::new(
        &clients,
        env.watch_dir.clone(),
        env.upload_prefix.clone(),
        env.stable(),
    )
    // a rented box: what is in storage has no reason to stay on it
    .deleting_uploaded();
    let stopped = match &env.models_dir {
        Some(models_dir) => {
            let doorbell = WsDoorbell::new(env.ws_url.clone(), env.token.clone());
            let mut work = WorkQ::new(&clients, doorbell, models_dir.clone(), WORK_POLL);
            // the token is one and the same: refused to either, it is refused
            tokio::select! {
                stopped = output_listener.run() => stopped?,
                stopped = work.run() => stopped,
            }
        }
        None => output_listener.run().await?,
    };
    match stopped {
        Stopped::TokenRefused => {
            // `exit` runs no destructors, and this one sends what sentry still holds
            drop(sentry);
            std::process::exit(TOKEN_REFUSED_EXIT)
        }
    }
}

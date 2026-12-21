//! Runs on the GPU machine, which isn't fully trusted: it wires no AWS client and reads no
//! AWS credentials. All it can do is upload, with its worker token, to the urls the api signs.

use backend::{
    infras::plap::worker_uploads::TOKEN_REFUSED_EXIT,
    trigger::output_listener::{NewOutputListener, Stopped},
};

mod bootstrap;
mod env;

use bootstrap::client::ExternalClients;
use env::ExternalEnv;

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
    );
    match output_listener.run().await? {
        Stopped::TokenRefused => {
            // `exit` runs no destructors, and this one sends what sentry still holds
            drop(sentry);
            std::process::exit(TOKEN_REFUSED_EXIT)
        }
    }
}

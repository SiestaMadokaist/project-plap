//! Runs on the GPU machine, which isn't fully trusted: it wires no AWS client and reads no
//! AWS credentials. All it can do is log in to the api and upload to the urls it signs.

use backend::trigger::output_listener::NewOutputListener;

mod bootstrap;
mod env;

use bootstrap::client::ExternalClients;
use env::ExternalEnv;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    backend::init_env();
    let env = ExternalEnv::from_env();
    let _sentry = backend::init_sentry(env.sentry_dsn.as_deref(), &env.sentry_env);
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
    output_listener.run().await
}

use std::rc::Rc;

use backend::trigger::{commandq::CommandQ, output_listener::NewOutputListener};
use pkg::id::TraceId;

mod bootstrap;
mod env;

use bootstrap::{client::EC2DiffusionClients, repo::EC2DiffusionRepo};
use env::DiffusionEnv;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    backend::init_env();
    let env = DiffusionEnv::from_env();
    let _sentry = backend::init_sentry(env.sentry_dsn.as_deref(), &env.sentry_env);
    backend::init_tracing();
    // make sure no missing env in the build
    tracing::debug!("sanity run: {}", env.sanity_run());
    if env.sanity_run() {
        return Ok(());
    }
    let config = aws_config::from_env().load().await;
    let dynamo = aws_sdk_dynamodb::Client::new(&config);
    let watch_dir = env.watch_dir.clone();
    let repos = EC2DiffusionRepo::arc(&dynamo, env.stage());
    let base_clients = EC2DiffusionClients::new(&env, &config);
    let uid = uuid::Uuid::new_v4();
    let trace_id = TraceId::new(pkg::id::TraceFlag::ServerGenerated, uid);
    let context = domain::ctx::Context::guest(trace_id);
    let clients = Rc::new(base_clients.start(&context));
    let queue_handler = CommandQ::new(
        clients.as_ref(),
        repos.as_ref(),
        pkg::types::time::Second(1),
    );
    let blacklists = &env.blacklist_tags();
    // let blacklists = env.blacklist_tags();
    let output_listener =
        NewOutputListener::new(clients.as_ref(), repos.as_ref(), watch_dir, blacklists);
    tokio::try_join!(queue_handler.run(), output_listener.run())?;
    Ok(())
}

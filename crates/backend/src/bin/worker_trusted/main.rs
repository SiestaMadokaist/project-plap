use std::rc::Rc;

use backend::trigger::{commandq::CommandQ, output_listener::NewOutputListener};
use pkg::id::TraceId;

mod bootstrap;
mod env;

use bootstrap::{
    client::{EC2DiffusionClients, Uploader},
    engine_dns, ready,
    repo::EC2DiffusionRepo,
};
use env::{DiffusionEnv, RemoteEnv};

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
    let Some(remote) = &env.remote else {
        tracing::info!("local worker: outputs stay here, the engine's DNS name is left alone");
        queue_handler.run().await;
        return Ok(());
    };
    // side by side: an upload goes on while the queue runs. The queue never ends, so this
    // returns only if the uploader can't start (wrong key or address).
    let work = async {
        tokio::select! {
            () = queue_handler.run() => Ok(()),
            result = upload_outputs(remote) => result,
        }
    };
    let hosts = [env.t2i_host.0.as_str(), env.i2v_host.0.as_str()];
    let (result, (), ()) = tokio::join!(
        work,
        engine_dns::point_at_this_box(remote),
        ready::announce_when_ready(remote, &hosts),
    );
    result
}

async fn upload_outputs(env: &RemoteEnv) -> anyhow::Result<()> {
    let uploader = Uploader::new(env)?;
    NewOutputListener::new(
        &uploader,
        env.watch_dir.clone(),
        env.upload_prefix.clone(),
        env.stable,
    )
    .run()
    .await
}

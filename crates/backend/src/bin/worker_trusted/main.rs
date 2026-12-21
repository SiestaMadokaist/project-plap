use std::{rc::Rc, time::Duration};

use backend::{
    infras::plap::doorbell::WsDoorbell,
    trigger::{
        commandq::CommandQ,
        output_listener::{NewOutputListener, Stopped},
    },
};
use pkg::{auth::claims::JWT, id::TraceId};

mod bootstrap;
mod env;

use bootstrap::{
    client::{EC2DiffusionClients, Uploader},
    engine_dns, ready,
    repo::EC2DiffusionRepo,
};
use env::{DiffusionEnv, UploadEnv};

/// how often the queue is looked at when nothing rings: with a doorbell, and without one
const RUNG_POLL: Duration = Duration::from_secs(10);
const LONE_POLL: Duration = Duration::from_secs(1);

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
    // rung with the uploads' worker token: without one there is only the poll
    let (ws_url, token) = match &env.upload {
        Some(upload) => (env.ws_url.clone(), upload.token.clone()),
        None => (None, JWT(String::new())),
    };
    let poll = if ws_url.is_some() {
        RUNG_POLL
    } else {
        LONE_POLL
    };
    let doorbell = WsDoorbell::new(ws_url, token);
    let mut queue_handler = CommandQ::new(clients.as_ref(), repos.as_ref(), doorbell, poll);
    let upload = async {
        match &env.upload {
            Some(upload) => upload_outputs(upload).await,
            None => {
                tracing::info!("UPLOAD_OUTPUT is false: outputs stay here");
                std::future::pending().await
            }
        }
    };
    // side by side: an upload goes on while the queue runs. The queue never ends, so this
    // returns only if the uploader can't start (the folder can't be read).
    let work = async {
        tokio::select! {
            () = queue_handler.run() => Ok(()),
            result = upload => result,
        }
    };
    let remote = async {
        let Some(remote) = &env.remote else {
            return tracing::info!("local worker: the engine's DNS name is left alone");
        };
        let hosts = [env.t2i_host.0.as_str(), env.i2v_host.0.as_str()];
        tokio::join!(
            engine_dns::point_at_this_box(remote),
            ready::announce_when_ready(remote, &hosts),
        );
    };
    let (result, ()) = tokio::join!(work, remote);
    result
}

async fn upload_outputs(env: &UploadEnv) -> anyhow::Result<()> {
    let uploader = Uploader::new(env)?;
    let mut listener = NewOutputListener::new(
        &uploader,
        env.watch_dir.clone(),
        env.upload_prefix.clone(),
        env.stable,
    );
    match listener.run().await? {
        // only the uploads end: this never returns, so the queue goes on
        Stopped::TokenRefused => std::future::pending().await,
    }
}

//! Uploads the files that show up in a watch folder, through urls signed by the PLAP api.

use std::time::{Duration, Instant};

pub mod api;
pub mod complete;
pub mod env;
pub mod wallet;
pub mod watch;
pub mod worker;

pub use env::Env;
pub use worker::Worker;

/// how often the watch folder is looked at
pub const SCAN_INTERVAL: Duration = Duration::from_secs(1);

pub fn init_env() {
    if let Ok(path) = std::env::var("ENV_PATH") {
        let _ = dotenvy::from_filename(path);
    }
}

pub async fn run(env: Env) -> anyhow::Result<()> {
    let mut worker = Worker::new(&env)?;
    worker.start().await?;
    tracing::info!("watching {}", env.watch_dir.display());
    loop {
        tokio::time::sleep(SCAN_INTERVAL).await;
        if let Err(e) = worker.tick(Instant::now()).await {
            tracing::warn!("scan failed, will retry: {e:#}");
        }
    }
}

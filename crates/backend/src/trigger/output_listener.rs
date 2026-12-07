//! Uploads the files that show up in the output folder.
//!
//! The folder is looked at rather than subscribed to: that also works where file events don't
//! arrive (network mounts, WSL's `/mnt`), and sees files that were renamed into place.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::Context;
use domain::storage::StoragePrefix;

use crate::application::{
    ports::clients::uploads::UploadClient,
    usecases::agent::save_output::{FileVersion, SaveError, SaveOutput, SaveOutputClients},
};

pub mod tracker;

use tracker::Tracker;

/// how often the folder is looked at
const SCAN_INTERVAL: Duration = Duration::from_secs(1);

pub struct NewOutputListener<'a, C: SaveOutputClients> {
    clients: &'a C,
    dir: PathBuf,
    prefix: StoragePrefix,
    tracker: Tracker,
}

/// the files under `dir` right now
async fn scan(dir: &Path) -> anyhow::Result<Vec<(PathBuf, FileVersion)>> {
    let dir = dir.to_path_buf();
    Ok(tokio::task::spawn_blocking(move || tracker::scan(&dir)).await??)
}

impl<'a, C: SaveOutputClients> NewOutputListener<'a, C> {
    /// `stable`: how long a file must stay unchanged before it is looked into
    pub fn new(clients: &'a C, dir: PathBuf, prefix: StoragePrefix, stable: Duration) -> Self {
        Self {
            clients,
            dir,
            prefix,
            tracker: Tracker::new(stable),
        }
    }

    /// Logs in, so that a wrong key or address stops the worker right away, and takes
    /// note of the files that are already there: those are not uploaded.
    pub async fn start(&mut self) -> anyhow::Result<()> {
        self.clients
            .upload_client()
            .login()
            .await
            .context("login failed")?;
        let now = Instant::now();
        let files = scan(&self.dir).await.context("can't read WATCH_DIR")?;
        tracing::info!("ignoring the {} files already there", files.len());
        for (path, version) in files {
            self.tracker.baseline(path, version, now);
        }
        Ok(())
    }

    /// one look at the folder, uploading what is complete
    pub async fn tick(&mut self, now: Instant) -> anyhow::Result<()> {
        let files = scan(&self.dir).await?;
        let present: HashSet<PathBuf> = files.iter().map(|(path, _)| path.clone()).collect();
        for (path, version) in files {
            if !self.tracker.observe(&path, version, now) {
                continue;
            }
            let saved = SaveOutput::new(self.clients, &path, version, &self.prefix)
                .exec()
                .await;
            self.record(&path, saved, now);
        }
        self.tracker.retain(&present);
        Ok(())
    }

    /// one file failing never stops the others
    fn record(&mut self, path: &Path, saved: Result<String, SaveError>, now: Instant) {
        let shown = path.display();
        match saved {
            Ok(target) => {
                tracing::info!("uploaded {shown} to {target}");
                self.tracker.uploaded(path);
            }
            Err(SaveError::Changed) => tracing::info!("{shown} changed, waiting"),
            Err(SaveError::Incomplete(why)) => {
                if self.tracker.incomplete(path) {
                    tracing::warn!("not uploading {shown} yet: {why}");
                }
            }
            Err(SaveError::Permanent(why)) => {
                tracing::warn!("skipping {shown}: {why}");
                self.tracker.skip(path);
            }
            Err(SaveError::Retry(e)) => {
                let again = self.tracker.failed(path, now);
                tracing::warn!("uploading {shown} failed: {e} (retry: {again})");
            }
        }
    }

    pub async fn run(&mut self) -> anyhow::Result<()> {
        self.start().await?;
        tracing::info!("watching {}", self.dir.display());
        loop {
            tokio::time::sleep(SCAN_INTERVAL).await;
            if let Err(e) = self.tick(Instant::now()).await {
                tracing::warn!("scan failed, will retry: {e:#}");
            }
        }
    }
}

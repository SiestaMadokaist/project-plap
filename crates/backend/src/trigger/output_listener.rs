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

use crate::application::usecases::agent::save_output::{
    FileVersion, SaveError, SaveOutput, SaveOutputClients,
};

pub mod tracker;

use tracker::Tracker;

/// how often the folder is looked at
const SCAN_INTERVAL: Duration = Duration::from_secs(1);

/// Why `run` came back without an error. It never comes back otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// `SaveError::TokenRefused`: this process can upload nothing more. The files not uploaded
    /// stay in the folder. The **caller** decides what that ends: `worker-external` exits with
    /// `TOKEN_REFUSED_EXIT`; `worker-trusted` ends only its uploads, and its queue goes on.
    TokenRefused,
}

/// A file written to since `version` was read is kept: the next look finds it changed, and
/// uploads it again. A failure is only logged, the upload has happened.
fn remove_uploaded(path: &Path, version: FileVersion) {
    let removed = std::fs::metadata(path).and_then(|meta| {
        if meta.len() == version.size && meta.modified()? == version.modified {
            std::fs::remove_file(path)?;
        }
        Ok(())
    });
    if let Err(e) = removed {
        tracing::warn!("could not remove {}: {e}", path.display());
    }
}

pub struct NewOutputListener<'a, C: SaveOutputClients> {
    clients: &'a C,
    dir: PathBuf,
    prefix: StoragePrefix,
    tracker: Tracker,
    delete_uploaded: bool,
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
            delete_uploaded: false,
        }
    }

    /// Removes each file from `dir` once it is uploaded, as long as it is still the version
    /// that was. Every other file stays: one not uploaded, or there before `start`.
    pub fn deleting_uploaded(mut self) -> Self {
        self.delete_uploaded = true;
        self
    }

    /// Takes note of the files that are already there: those are not uploaded. There is no login
    /// to try first: a bad token or address shows at the first upload.
    pub async fn start(&mut self) -> anyhow::Result<()> {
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
        self.look(now).await.map(|_| ())
    }

    /// `tick`, saying whether the uploads are over. Nothing more is asked once they are.
    async fn look(&mut self, now: Instant) -> anyhow::Result<Option<Stopped>> {
        let files = scan(&self.dir).await?;
        let present: HashSet<PathBuf> = files.iter().map(|(path, _)| path.clone()).collect();
        for (path, version) in files {
            if !self.tracker.observe(&path, version, now) {
                continue;
            }
            let saved = SaveOutput::new(self.clients, &path, version, &self.prefix)
                .exec()
                .await;
            if let Some(stopped) = self.record(&path, version, saved, now) {
                return Ok(Some(stopped));
            }
        }
        self.tracker.retain(&present);
        Ok(None)
    }

    /// one file failing never stops the others
    fn record(
        &mut self,
        path: &Path,
        version: FileVersion,
        saved: Result<String, SaveError>,
        now: Instant,
    ) -> Option<Stopped> {
        let shown = path.display();
        match saved {
            Ok(target) => {
                tracing::info!("uploaded {shown} to {target}");
                // marked even when it is to be removed: a failed removal must not upload it again
                self.tracker.uploaded(path);
                if self.delete_uploaded {
                    remove_uploaded(path, version);
                }
            }
            Err(SaveError::TokenRefused) => {
                tracing::error!("the token was refused at {shown}: uploading nothing more");
                return Some(Stopped::TokenRefused);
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
        None
    }

    pub async fn run(&mut self) -> anyhow::Result<Stopped> {
        self.start().await?;
        tracing::info!("watching {}", self.dir.display());
        loop {
            tokio::time::sleep(SCAN_INTERVAL).await;
            match self.look(Instant::now()).await {
                Ok(Some(stopped)) => return Ok(stopped),
                Ok(None) => {}
                Err(e) => tracing::warn!("scan failed, will retry: {e:#}"),
            }
        }
    }
}

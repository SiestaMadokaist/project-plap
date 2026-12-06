use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::Context;
use domain::{errors::DomainError, storage::StoragePrefix};
use dto::resources::uploads::PresignUploadResponse;
use pkg::{auth::attribution::Attribution, types::strings::Filename};

use crate::{
    api::{self, PlapApi},
    complete::{self, Verdict},
    wallet::Wallet,
    watch::{self, Sig, Tracker},
    Env,
};

/// the header that makes an uploaded object public
const ACL: &str = "x-amz-acl";
const PUBLIC_READ: &str = "public-read";

/// why a file wasn't uploaded
#[derive(Debug)]
enum Failure {
    /// no use trying again
    Permanent(String),
    /// might work later
    Retry(DomainError),
    /// it was written to meanwhile; it will be looked at again once it settles
    Changed,
    /// it hasn't changed for a while, but its content still isn't all there: looked at
    /// again at every look, until it is
    Incomplete(String),
}

impl From<DomainError> for Failure {
    fn from(e: DomainError) -> Self {
        match e {
            // the api would refuse it every time
            DomainError::TransferTooLarge { .. } | DomainError::ValidationError(_) => {
                Failure::Permanent(e.to_string())
            }
            e => Failure::Retry(e),
        }
    }
}

pub struct Worker {
    api: PlapApi,
    http: reqwest::Client,
    tracker: Tracker,
    dir: PathBuf,
    prefix: StoragePrefix,
}

/// the files under `dir` right now
async fn scan(dir: &Path) -> anyhow::Result<Vec<(PathBuf, Sig)>> {
    let dir = dir.to_path_buf();
    let files = tokio::task::spawn_blocking(move || watch::scan(&dir)).await??;
    Ok(files)
}

/// the file's content, as long as it is still the file that was looked at
async fn read_unchanged(path: &Path, seen: Sig) -> Result<Vec<u8>, Failure> {
    let io = |e: std::io::Error| Failure::Retry(DomainError::UnknownError(e.to_string()));
    let bytes = tokio::fs::read(path).await.map_err(io)?;
    let meta = tokio::fs::metadata(path).await.map_err(io)?;
    let now = Sig {
        size: meta.len(),
        modified: meta.modified().map_err(io)?,
    };
    if now != seen || bytes.len() as u64 != seen.size {
        return Err(Failure::Changed);
    }
    Ok(bytes)
}

/// Public is a promise of this worker: it never uploads without the signed public ACL,
/// and the header can't be added to an url that wasn't signed with it.
fn require_public_read(signed: &PresignUploadResponse) -> Result<(), Failure> {
    let acl = signed.headers.get(ACL).map(String::as_str);
    if acl == Some(PUBLIC_READ) {
        return Ok(());
    }
    Err(Failure::Permanent(format!(
        "the api didn't sign `{ACL}: {PUBLIC_READ}`, refusing to upload a private file"
    )))
}

/// The bucket host and key the file was stored under, e.g.
/// `https://my-bucket.s3.us-east-1.amazonaws.com/alice/2026-12-03/outputs/a.png`.
/// The query is dropped: it holds the signature.
fn destination(signed: &PresignUploadResponse) -> String {
    let url = signed.url.split('?').next().unwrap_or_default();
    url.to_string()
}

impl Worker {
    pub fn new(env: &Env) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(300))
            .build()?;
        let wallet = Wallet::new(&env.wallet_privkey)?;
        tracing::info!("wallet address: {}", wallet.address().get().s);
        Ok(Self {
            api: PlapApi::new(http.clone(), env.api_base.clone(), wallet),
            http,
            tracker: Tracker::new(env.settle),
            dir: env.watch_dir.clone(),
            prefix: env.upload_prefix.clone(),
        })
    }

    /// Logs in, so that a wrong key or address stops the worker right away, and takes
    /// note of the files that are already there.
    pub async fn start(&mut self) -> anyhow::Result<()> {
        self.api.login().await.context("login failed")?;
        let now = Instant::now();
        let files = scan(&self.dir).await.context("can't read WATCH_DIR")?;
        tracing::info!("ignoring the {} files already there", files.len());
        for (path, sig) in files {
            self.tracker.baseline(path, sig, now);
        }
        Ok(())
    }

    /// one look at the folder, uploading what is complete
    pub async fn tick(&mut self, now: Instant) -> anyhow::Result<()> {
        let files = scan(&self.dir).await?;
        let present: HashSet<PathBuf> = files.iter().map(|(path, _)| path.clone()).collect();
        for (path, sig) in files {
            if !self.tracker.observe(&path, sig, now) {
                continue;
            }
            match self.upload(&path, sig).await {
                Ok(target) => {
                    tracing::info!("uploaded {} to {target}", path.display());
                    self.tracker.uploaded(&path);
                }
                Err(Failure::Changed) => tracing::info!("{} changed, waiting", path.display()),
                Err(Failure::Incomplete(why)) => {
                    if self.tracker.incomplete(&path) {
                        tracing::warn!("not uploading {} yet: {why}", path.display());
                    }
                }
                Err(Failure::Permanent(why)) => {
                    tracing::warn!("skipping {}: {why}", path.display());
                    self.tracker.skip(&path);
                }
                Err(Failure::Retry(e)) => {
                    let again = self.tracker.failed(&path, now);
                    tracing::warn!("uploading {} failed: {e} (retry: {again})", path.display());
                }
            }
        }
        self.tracker.retain(&present);
        Ok(())
    }

    /// Returns where the file went: the signed url without its query (the signature).
    async fn upload(&mut self, path: &Path, seen: Sig) -> Result<String, Failure> {
        let name = path.file_name().and_then(|n| n.to_str());
        let name = name.ok_or_else(|| Failure::Permanent("the name isn't utf-8".into()))?;
        let filename = Filename::try_from(name.to_string())
            .map_err(|e| Failure::Permanent(format!("not an acceptable file name: {e}")))?;
        Self::assert_complete(path, seen).await?;
        // the size is asked for first: a file the api won't take is never read
        let signed = self.presign(name, seen.size, filename).await?;
        require_public_read(&signed)?;
        let bytes = read_unchanged(path, seen).await?;
        api::put(&self.http, &signed, bytes).await?;
        Ok(destination(&signed))
    }

    /// A file the api asked ComfyUI to name after a proof goes to the folder of the user that
    /// asked for it. One with no proof, or one the api doesn't take (it expired, say), goes to
    /// the worker's own folder.
    async fn presign(
        &mut self,
        name: &str,
        size: u64,
        filename: Filename,
    ) -> Result<PresignUploadResponse, DomainError> {
        let prefix = self.prefix.clone();
        let Some(who) = Attribution::from_file_name(name) else {
            return self.api.presign(size, prefix, filename).await;
        };
        match self
            .api
            .presign_attributed(&who, size, prefix.clone(), filename.clone())
            .await
        {
            Err(DomainError::ValidationError(why)) => {
                tracing::warn!("{name}: {why}, uploading it as the worker's own");
                self.api.presign(size, prefix, filename).await
            }
            other => other,
        }
    }

    /// A writer that is stalled leaves a file that looks settled but isn't finished.
    async fn assert_complete(path: &Path, seen: Sig) -> Result<(), Failure> {
        let unknown = |e: String| Failure::Retry(DomainError::UnknownError(e));
        let checked = path.to_path_buf();
        let verdict =
            tokio::task::spawn_blocking(move || complete::check_file(&checked, seen.size))
                .await
                .map_err(|e| unknown(e.to_string()))?
                .map_err(|e| unknown(e.to_string()))?;
        match verdict {
            Verdict::Complete => Ok(()),
            Verdict::Incomplete(why) => Err(Failure::Incomplete(why)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::storage::StoragePath;

    #[test]
    fn destination_hides_the_signature() {
        let signed = PresignUploadResponse {
            url: "https://b.s3.us-east-1.amazonaws.com/u/a.png?X-Amz-Signature=secret".into(),
            headers: Default::default(),
            path: StoragePath("u/a.png".into()),
            public_url: String::new(),
        };
        assert_eq!(
            destination(&signed),
            "https://b.s3.us-east-1.amazonaws.com/u/a.png"
        );
    }
}

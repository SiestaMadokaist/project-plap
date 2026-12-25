use std::path::{Path, PathBuf};

use domain::{commands::transfer::TransferJob, errors::DomainError};
use reqwest::{header, StatusCode};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::application::ports::clients::downloader::Downloader;

/// Streams the url with `reqwest`, resuming with `Range`. Its client must have **no total
/// timeout** (the uploader's has 300 s), only a connect and a read one, and no credentials.
///
/// hugging face, later: another `Downloader` that runs `aria2c`. Not for civitai, which refuses it.
pub struct HttpDownloader {
    client: reqwest::Client,
}

impl HttpDownloader {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

impl Downloader for HttpDownloader {
    async fn download(&self, job: &TransferJob, models_dir: &Path) -> Result<u64, DomainError> {
        let name = job.filename.as_str();
        if matches!(name, "" | "." | "..") || name.contains(['/', '\\']) {
            return Err(DomainError::ValidationError(format!(
                "not a file name: {name}"
            )));
        }
        let dir = models_dir.join(job.folder.to_string());
        tokio::fs::create_dir_all(&dir).await.map_err(disk)?;
        let target = dir.join(name);
        if let Some(size) = size_of(&target).await? {
            if matches(&target, job.sha256.as_deref()).await? {
                return Ok(size);
            }
        }
        let part = dir.join(format!("{name}.part"));
        self.fetch(job, &part).await?;
        if !matches(&part, job.sha256.as_deref()).await? {
            tokio::fs::remove_file(&part).await.map_err(disk)?;
            return Err(DomainError::ValidationError(format!(
                "{name}: the sha256 does not match"
            )));
        }
        let size = size_of(&part).await?.unwrap_or_default();
        tokio::fs::rename(&part, &target).await.map_err(disk)?;
        Ok(size)
    }
}

impl HttpDownloader {
    /// brings `part` up to the whole file, continuing from what it holds
    async fn fetch(&self, job: &TransferJob, part: &PathBuf) -> Result<(), DomainError> {
        let have = size_of(part).await?.unwrap_or_default();
        let mut request = self.client.get(&job.url.0);
        if have > 0 {
            request = request.header(header::RANGE, format!("bytes={have}-"));
        }
        let mut response = request.send().await.map_err(network)?;
        let status = response.status();
        // nothing past what is here: it is whole, or it is not this file
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            if job.sha256.is_some() || job.size == Some(have) {
                return Ok(());
            }
            tokio::fs::remove_file(part).await.map_err(disk)?;
            return Err(DomainError::ApiError(
                "download: what was here did not fit, starting over".into(),
            ));
        }
        if !status.is_success() {
            return Err(DomainError::ApiError(format!("download: {status}")));
        }
        let resumed = status == StatusCode::PARTIAL_CONTENT;
        if resumed {
            let range = response.headers().get(header::CONTENT_RANGE);
            let from_here = range
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with(&format!("bytes {have}-")));
            if !from_here {
                return Err(DomainError::ApiError(
                    "download: resumed from the wrong place".into(),
                ));
            }
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(part)
            .await
            .map_err(disk)?;
        while let Some(chunk) = response.chunk().await.map_err(network)? {
            file.write_all(&chunk).await.map_err(disk)?;
        }
        file.flush().await.map_err(disk)
    }
}

fn disk(e: std::io::Error) -> DomainError {
    DomainError::UnknownError(format!("download: {e}"))
}

fn network(e: reqwest::Error) -> DomainError {
    // the url is signed
    DomainError::HttpConnectionFailed(e.without_url().to_string())
}

/// `None`: there is no such file
async fn size_of(path: &Path) -> Result<Option<u64>, DomainError> {
    match tokio::fs::metadata(path).await {
        Ok(meta) => Ok(Some(meta.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(disk(e)),
    }
}

/// whether the file has this hash; with none to check against, it does
async fn matches(path: &Path, sha256: Option<&str>) -> Result<bool, DomainError> {
    let Some(wanted) = sha256 else {
        return Ok(true);
    };
    let path = path.to_path_buf();
    let found = tokio::task::spawn_blocking(move || -> std::io::Result<String> {
        let mut hasher = Sha256::new();
        std::io::copy(&mut std::fs::File::open(path)?, &mut hasher)?;
        Ok(hex::encode(hasher.finalize()))
    })
    .await
    .map_err(|e| DomainError::UnknownError(e.to_string()))?
    .map_err(disk)?;
    Ok(found.eq_ignore_ascii_case(wanted))
}

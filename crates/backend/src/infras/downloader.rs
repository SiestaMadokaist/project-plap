use std::path::Path;

use domain::{commands::transfer::TransferJob, errors::DomainError};

use crate::application::ports::clients::downloader::Downloader;

/// Streams the url with `reqwest`, resuming with `Range`. Its client must have **no total
/// timeout** (the uploader's has 300 s), only a connect and a read one, and no credentials.
///
/// hugging face, later: another `Downloader` that runs `aria2c`. Not for civitai, which refuses it.
#[allow(dead_code)] // skeleton: nothing reads the field yet
pub struct HttpDownloader {
    client: reqwest::Client,
}

impl HttpDownloader {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

impl Downloader for HttpDownloader {
    async fn download(&self, _job: &TransferJob, _models_dir: &Path) -> Result<u64, DomainError> {
        todo!("download: resume into .part, check sha256, rename")
    }
}

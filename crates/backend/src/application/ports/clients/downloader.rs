use std::path::Path;

use domain::{commands::transfer::TransferJob, errors::DomainError};

/// Fetches a job's file into the models folder.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait Downloader {
    /// Puts the file at `<models_dir>/<job.folder>/<job.filename>` and gives its size in bytes.
    ///
    /// It downloads into `<filename>.part`, **resumes** from what is there, checks `sha256`, and
    /// only then renames: a file under its real name is whole. One already there and matching is
    /// not downloaded again. A wrong hash removes the `.part`. No error may hold the url.
    async fn download(&self, job: &TransferJob, models_dir: &Path) -> Result<u64, DomainError>;
}

//! Uploads one generated file.

use std::{path::Path, time::SystemTime};

use domain::{errors::DomainError, storage::StoragePrefix};
use dto::resources::uploads::{
    PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse,
};
use pkg::{auth::attribution::Attribution, macros::trait_clients, types::strings::Filename};

use crate::application::ports::clients::{container::HasUploadClient, uploads::UploadClient};

pub mod complete;

use complete::Verdict;

/// the header that makes an uploaded object public
const ACL: &str = "x-amz-acl";
const PUBLIC_READ: &str = "public-read";

trait_clients!(SaveOutputClients, HasUploadClient);

/// The state of a file at one look: another one means it was written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileVersion {
    pub size: u64,
    pub modified: SystemTime,
}

/// why a file wasn't uploaded
#[derive(Debug)]
pub enum SaveError {
    /// no use trying again
    Permanent(String),
    /// might work later
    Retry(DomainError),
    /// it was written to meanwhile
    Changed,
    /// it stopped changing, but its content isn't all there
    Incomplete(String),
    /// the api refused the worker's token (`DomainError::NotAllowed`): nothing more can be
    /// uploaded by this process, so it is neither retried nor the file's fault
    TokenRefused,
}

impl From<DomainError> for SaveError {
    fn from(e: DomainError) -> Self {
        match e {
            DomainError::NotAllowed(_) => SaveError::TokenRefused,
            // the api would refuse it every time
            DomainError::TransferTooLarge { .. } | DomainError::ValidationError(_) => {
                SaveError::Permanent(e.to_string())
            }
            e => SaveError::Retry(e),
        }
    }
}

fn io(e: std::io::Error) -> SaveError {
    SaveError::Retry(DomainError::UnknownError(e.to_string()))
}

pub struct SaveOutput<'a, C: SaveOutputClients> {
    clients: &'a C,
    path: &'a Path,
    seen: FileVersion,
    prefix: &'a StoragePrefix,
}

impl<'a, C: SaveOutputClients> SaveOutput<'a, C> {
    pub fn new(
        clients: &'a C,
        path: &'a Path,
        seen: FileVersion,
        prefix: &'a StoragePrefix,
    ) -> Self {
        Self {
            clients,
            path,
            seen,
            prefix,
        }
    }

    /// Returns where the file went: the signed url without its query (the signature).
    pub async fn exec(&self) -> Result<String, SaveError> {
        let name = self.path.file_name().and_then(|n| n.to_str());
        let name = name.ok_or_else(|| SaveError::Permanent("the name isn't utf-8".into()))?;
        let filename = Filename::try_from(name.to_string())
            .map_err(|e| SaveError::Permanent(format!("not an acceptable file name: {e}")))?;
        self.assert_complete().await?;
        // the size is asked for first: a file the api won't take is never read
        let signed = self.presign(name, filename).await?;
        require_public_read(&signed)?;
        let bytes = self.read_unchanged().await?;
        self.clients.upload_client().put(&signed, bytes).await?;
        Ok(destination(&signed))
    }

    /// A writer that is stalled leaves a file that looks stable but isn't finished.
    async fn assert_complete(&self) -> Result<(), SaveError> {
        let (path, size) = (self.path.to_path_buf(), self.seen.size);
        let verdict = tokio::task::spawn_blocking(move || complete::check_file(&path, size))
            .await
            .map_err(|e| SaveError::Retry(DomainError::UnknownError(e.to_string())))?
            .map_err(io)?;
        match verdict {
            Verdict::Complete => Ok(()),
            Verdict::Incomplete(why) => Err(SaveError::Incomplete(why)),
        }
    }

    /// A file named after a proof from the api goes to the folder of the user that asked for
    /// it. One with no proof, or one the api answers `ValidationError` to (it expired, say),
    /// goes to the worker's own folder (`UploadClient::presign`). Every other error is passed
    /// on: `NotAllowed` is the token refused, not the proof.
    async fn presign(
        &self,
        name: &str,
        filename: Filename,
    ) -> Result<PresignUploadResponse, DomainError> {
        let upload = self.clients.upload_client();
        let own = PresignUploadPayload {
            size: self.seen.size,
            filename,
            prefix: self.prefix.clone(),
        };
        let Some(who) = Attribution::from_file_name(name) else {
            return upload.presign(&own).await;
        };
        let theirs = PresignAttributedPayload {
            username: who.username,
            issued_at: who.issued_at,
            signature: who.mac,
            size: own.size,
            filename: own.filename.clone(),
            prefix: own.prefix.clone(),
        };
        match upload.presign_attributed(&theirs).await {
            Err(DomainError::ValidationError(why)) => {
                tracing::warn!("{name}: {why}, uploading it as the worker's own");
                upload.presign(&own).await
            }
            other => other,
        }
    }

    /// the content, as long as it is still the file that was looked at
    async fn read_unchanged(&self) -> Result<Vec<u8>, SaveError> {
        let bytes = tokio::fs::read(self.path).await.map_err(io)?;
        let meta = tokio::fs::metadata(self.path).await.map_err(io)?;
        let now = FileVersion {
            size: meta.len(),
            modified: meta.modified().map_err(io)?,
        };
        if now != self.seen || bytes.len() as u64 != self.seen.size {
            return Err(SaveError::Changed);
        }
        Ok(bytes)
    }
}

/// Public is a promise of this worker: it never uploads without the signed public ACL,
/// and the header can't be added to an url that wasn't signed with it.
fn require_public_read(signed: &PresignUploadResponse) -> Result<(), SaveError> {
    if signed.headers.get(ACL).map(String::as_str) == Some(PUBLIC_READ) {
        return Ok(());
    }
    Err(SaveError::Permanent(format!(
        "the api didn't sign `{ACL}: {PUBLIC_READ}`, refusing to upload a private file"
    )))
}

/// the bucket host and key, without the query that holds the signature
fn destination(signed: &PresignUploadResponse) -> String {
    signed.url.split('?').next().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use domain::storage::StoragePath;

    use super::*;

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

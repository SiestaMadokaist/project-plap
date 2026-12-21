//! Uploads one generated file.

use std::{path::Path, time::SystemTime};

use domain::{errors::DomainError, storage::StoragePrefix};
use dto::resources::uploads::{PresignAttributedPayload, PresignUploadResponse};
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

/// What became of a file that was looked at and is complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    /// where it went: the signed url without its query (the signature)
    Uploaded(String),
    /// no usable proof in its name (none, or the api refused it: expired, invalid). It is left
    /// where it is, and not looked at again. PARKED(unproofed-uploads), see `todos/parked.md`.
    Unproofed,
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

    /// Uploads it for the user its name proves, or says why not. A file with no usable proof is
    /// `Ok(Saved::Unproofed)`, decided before the file is read.
    pub async fn exec(&self) -> Result<Saved, SaveError> {
        let name = self.path.file_name().and_then(|n| n.to_str());
        let name = name.ok_or_else(|| SaveError::Permanent("the name isn't utf-8".into()))?;
        let filename = Filename::try_from(name.to_string())
            .map_err(|e| SaveError::Permanent(format!("not an acceptable file name: {e}")))?;
        self.assert_complete().await?;
        // the size is asked for first: a file the api won't take is never read
        let Some(signed) = self.presign(name, filename).await? else {
            return Ok(Saved::Unproofed);
        };
        require_public_read(&signed)?;
        let bytes = self.read_unchanged().await?;
        self.clients.upload_client().put(&signed, bytes).await?;
        Ok(Saved::Uploaded(destination(&signed)))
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

    /// The signed url for a file named after a proof from the api. `None` when there is no usable
    /// proof: no proof in the name, or the api answers `ValidationError` to it. Every other error
    /// is passed on (`NotAllowed` becomes `SaveError::TokenRefused`).
    async fn presign(
        &self,
        name: &str,
        filename: Filename,
    ) -> Result<Option<PresignUploadResponse>, DomainError> {
        // PARKED(unproofed-uploads): a file with no usable proof is not uploaded and stays on the
        // machine, "for now". See `todos/parked.md`.
        let Some(who) = Attribution::from_file_name(name) else {
            return Ok(None);
        };
        let theirs = PresignAttributedPayload {
            username: who.username,
            issued_at: who.issued_at,
            signature: who.mac,
            size: self.seen.size,
            filename,
            prefix: self.prefix.clone(),
        };
        match self
            .clients
            .upload_client()
            .presign_attributed(&theirs)
            .await
        {
            Ok(signed) => Ok(Some(signed)),
            Err(DomainError::ValidationError(why)) => {
                tracing::warn!("{name}: {why}");
                Ok(None)
            }
            Err(e) => Err(e),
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

use domain::errors::DomainError;
use dto::resources::uploads::{
    PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse,
};

/// Uploading through the PLAP api, for a machine that has no storage access of its own: the
/// api signs an url, and the file is put there.
#[allow(async_fn_in_trait)]
pub trait UploadClient {
    /// logs in; the presigns do it by themselves when the session ends
    async fn login(&self) -> Result<(), DomainError>;
    /// into the folder of whoever is logged in
    async fn presign(
        &self,
        payload: &PresignUploadPayload,
    ) -> Result<PresignUploadResponse, DomainError>;
    /// into the folder of the user the proof names
    async fn presign_attributed(
        &self,
        payload: &PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError>;
    async fn put(&self, signed: &PresignUploadResponse, bytes: Vec<u8>) -> Result<(), DomainError>;
}

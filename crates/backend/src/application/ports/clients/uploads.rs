use domain::errors::DomainError;
use dto::resources::uploads::{
    PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse,
};

/// Uploading through the PLAP api, for a worker: the api signs an url, and the file is put
/// there. A worker's token is all it has, so there is no login. It never chooses a storage path:
/// the api makes the key from the proof, or from the token's slot.
#[allow(async_fn_in_trait)]
pub trait UploadClient {
    /// into the worker's own folder, `worker/<slot>/`: a file made for no user
    async fn presign(
        &self,
        payload: &PresignUploadPayload,
    ) -> Result<PresignUploadResponse, DomainError>;
    /// into the folder of the user the proof names. `NotAllowed` means the **token** was refused
    /// (expired, slot ended or taken) and is final; `ValidationError` means this proof was.
    async fn presign_attributed(
        &self,
        payload: &PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError>;
    async fn put(&self, signed: &PresignUploadResponse, bytes: Vec<u8>) -> Result<(), DomainError>;
}

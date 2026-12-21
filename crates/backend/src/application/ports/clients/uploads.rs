use domain::errors::DomainError;
use dto::resources::uploads::{
    PresignAttributedPayload, PresignUploadResponse,
};

/// Uploading through the PLAP api, for a worker: the api signs an url, and the file is put
/// there. A worker has a token and no folder of its own, so it can only upload for the user a
/// file's proof names: there is no login and no unattributed presign.
#[allow(async_fn_in_trait)]
pub trait UploadClient {
    /// into the folder of the user the proof names. `NotAllowed` means the **token** was refused
    /// (expired, slot ended or taken) and is final; `ValidationError` means this proof was.
    async fn presign_attributed(
        &self,
        payload: &PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError>;
    async fn put(&self, signed: &PresignUploadResponse, bytes: Vec<u8>) -> Result<(), DomainError>;
}

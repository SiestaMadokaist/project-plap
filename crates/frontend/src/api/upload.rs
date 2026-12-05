//! Uploading a file straight to storage, through a presigned url from the API.

use domain::{
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
};
use dto::{
    resources::uploads::{PresignUploadPayload, PresignUploadResponse},
    response::Response,
};
use gloo_net::http::Request;
use pkg::{
    auth::claims::JWT,
    types::strings::{Filename, URL},
};
use web_sys::File;

#[derive(Clone)]
pub struct UploadApi {
    auth: JWT,
    host: URL,
}

impl UploadApi {
    pub fn new(auth: JWT, host: URL) -> Self {
        Self { auth, host }
    }

    /// Stores `file` as `filename` under `prefix` and returns the object's url,
    /// without the signature. Whether it can be read through that url is up to
    /// the bucket.
    pub async fn upload(
        &self,
        file: &File,
        prefix: StoragePrefix,
        filename: Filename,
    ) -> Result<URL, DomainError> {
        // a `Blob` size is a whole number that fits a `u64`
        let size = file.size() as u64;
        let signed = self.presign(size, prefix, filename).await?;

        // no `Authorization` header: the signature in the url is the permission.
        // The signature also covers the headers the API asked for (such as the
        // ACL), so a request without them is refused.
        let request = signed
            .headers
            .iter()
            .fold(Request::put(&signed.url), |request, (name, value)| {
                request.header(name, value)
            });
        let response = request
            .body(file)
            .map_err(|x| DomainError::Serialize(x.to_string()))?
            .send()
            .await
            .map_err(|x| DomainError::HttpConnectionFailed(x.to_string()))?;
        if !response.ok() {
            return Err(DomainError::ApiError(format!(
                "storage refused the upload of {}: HTTP {}",
                StoragePath(signed.path.0),
                response.status()
            )));
        }
        let url = signed.url.split('?').next().unwrap_or_default();
        Ok(URL(url.to_string()))
    }

    async fn presign(
        &self,
        size: u64,
        prefix: StoragePrefix,
        filename: Filename,
    ) -> Result<PresignUploadResponse, DomainError> {
        let payload = PresignUploadPayload {
            size,
            filename,
            prefix,
        };
        let url = self.host.e("/hq/upload/presign");
        let request = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        request.headers().set("Authorization", &self.auth.0);
        let reply: Response<PresignUploadResponse> = request
            .send()
            .await
            .map_err(|x| DomainError::HttpConnectionFailed(x.to_string()))?
            .json()
            .await
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        reply.get()
    }
}

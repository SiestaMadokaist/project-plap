//! Uploading a file straight to storage, through a presigned url from the API.

use chrono::NaiveDate;
use domain::{
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
    storyboard::inference::Medium,
};
use dto::{
    resources::uploads::{
        PresignUploadPayload, PresignUploadResponse, UploadDatesResponse, UploadListPayload,
        UploadListResponse, UploadedFile,
    },
    response::{Response, DTO},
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
        // older servers don't send it: the signed url without its signature
        let public = match signed.public_url.as_str() {
            "" => signed.url.split('?').next().unwrap_or_default(),
            url => url,
        };
        Ok(URL(public.to_string()))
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
        self.send(request).await
    }

    /// The days the logged-in user has uploads on, newest first.
    pub async fn dates(&self) -> Result<Vec<NaiveDate>, DomainError> {
        let url = self.host.e("/hq/upload/dates");
        let request = Request::post(&url.0)
            .build()
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self.send::<UploadDatesResponse>(request).await?.dates)
    }

    /// Every `medium` output of the logged-in user on `date`, oldest first.
    pub async fn list(
        &self,
        date: NaiveDate,
        medium: Medium,
    ) -> Result<Vec<UploadedFile>, DomainError> {
        let url = self.host.e("/hq/upload/list");
        let request = Request::post(&url.0)
            .json(&UploadListPayload { date, medium })
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self.send::<UploadListResponse>(request).await?.files)
    }

    async fn send<D: DTO>(&self, request: Request) -> Result<D, DomainError> {
        request.headers().set("Authorization", &self.auth.0);
        let reply: Response<D> = request
            .send()
            .await
            .map_err(|x| DomainError::HttpConnectionFailed(x.to_string()))?
            .json()
            .await
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        reply.get()
    }
}

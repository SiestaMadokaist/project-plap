//! The PLAP api, as an uploader on a **spawned machine** sees it: a worker token it was given, and
//! signed upload urls. No wallet and no login.

use domain::errors::DomainError;
use dto::{
    resources::uploads::{PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse},
    response::Response,
};
use pkg::{auth::claims::JWT, types::strings::URL};
use serde::Serialize;

use crate::application::ports::clients::uploads::UploadClient;

/// The exit code of an uploader whose token was refused (expired, the slot ended, the slot taken
/// by a newer machine). pm2's `stop_exit_codes` lists it (`playground/setup/dash/components/uploader.sh`),
/// so the process is not restarted: a restart would only ask again and be told no again. 77 is
/// `EX_NOPERM`, which is what this is.
pub const TOKEN_REFUSED_EXIT: i32 = 77;

fn snippet(text: &str) -> String {
    text.chars().take(200).collect()
}

fn unreachable(e: reqwest::Error) -> DomainError {
    // the url of an upload holds its signature
    DomainError::HttpConnectionFailed(e.without_url().to_string())
}

/// Holds the token for the life of the process and sends it as it is: it does not renew it, and
/// does not ask for another. A 403 (`DomainError::NotAllowed`) from the api is final: the caller
/// ends the process with `TOKEN_REFUSED_EXIT`. The api, not this process, tells the owner.
///
/// No `Debug`: it holds the token.
pub struct PlapWorkerUploads {
    client: reqwest::Client,
    base: URL,
    token: JWT,
}

impl PlapWorkerUploads {
    /// `client` is used for the uploads too, so it must carry no credentials of its own.
    pub fn new(client: reqwest::Client, base: URL, token: JWT) -> Self {
        Self {
            client,
            base,
            token,
        }
    }

    async fn post<B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<PresignUploadResponse, DomainError> {
        let response = self
            .client
            .post(self.base.e(path).0)
            .header(reqwest::header::AUTHORIZATION, &self.token.0)
            .json(body)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        let text = response.text().await.map_err(unreachable)?;
        // the api answers failures in the same envelope. Only its own `NotAllowed` is final: a
        // 403 from something in between is not the api refusing the token
        let reply: Response<PresignUploadResponse> = serde_json::from_str(&text).map_err(|_| {
            DomainError::HttpError(format!("unexpected answer ({status}): {}", snippet(&text)))
        })?;
        reply.get()
    }
}

impl UploadClient for PlapWorkerUploads {
    async fn presign(
        &self,
        payload: &PresignUploadPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        self.post("/hq/upload/presign/worker", payload).await
    }

    async fn presign_attributed(
        &self,
        payload: &PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        self.post("/hq/upload/presign/attributed", payload).await
    }

    async fn put(&self, signed: &PresignUploadResponse, bytes: Vec<u8>) -> Result<(), DomainError> {
        put_signed(&self.client, signed, bytes).await
    }
}

/// Sends the headers that were signed with the url, which also makes the object public.
/// `client` must carry no credentials of its own.
async fn put_signed(
    client: &reqwest::Client,
    signed: &PresignUploadResponse,
    bytes: Vec<u8>,
) -> Result<(), DomainError> {
    let mut request = client.put(&signed.url);
    for (name, value) in &signed.headers {
        request = request.header(name, value);
    }
    let response = request.body(bytes).send().await.map_err(unreachable)?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        return Err(DomainError::ApiError(format!(
            "storage refused {}: {status} {}",
            signed.path,
            snippet(&text)
        )));
    }
    Ok(())
}

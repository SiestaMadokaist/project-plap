//! The PLAP api, as an uploader on a **spawned machine** sees it: a worker token it was given, and
//! signed upload urls. No wallet and no login (`PlapUploads` is the one that logs in).

use domain::errors::DomainError;
use dto::{
    resources::uploads::{PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse},
    response::Response,
};
use pkg::{auth::claims::JWT, types::strings::URL};

use super::uploads::{put_signed, snippet, unreachable};
use crate::application::ports::clients::uploads::UploadClient;

/// The exit code of an uploader whose token was refused (expired, the slot ended, the slot taken
/// by a newer machine). pm2's `stop_exit_codes` lists it (`playground/setup/dash/components/uploader.sh`),
/// so the process is not restarted: a restart would only ask again and be told no again. 77 is
/// `EX_NOPERM`, which is what this is.
pub const TOKEN_REFUSED_EXIT: i32 = 77;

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
}

impl UploadClient for PlapWorkerUploads {
    /// A token has no login. The port still asks for one (`UploadClient::login`, "the presigns do
    /// it by themselves"): see "Open" in `todos/feats/workers-are-slots.md`, where it becomes a
    /// narrower port with no `login` and no unattributed `presign`, since a worker may call
    /// `presign_attributed` only.
    async fn login(&self) -> Result<(), DomainError> {
        Err(DomainError::NotImplemented)
    }

    /// Refused: a worker has no folder of its own, and the api does not route it for a worker.
    async fn presign(
        &self,
        _payload: &PresignUploadPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        Err(DomainError::NotImplemented)
    }

    async fn presign_attributed(
        &self,
        payload: &PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        let response = self
            .client
            .post(self.base.e("/hq/upload/presign/attributed").0)
            .header(reqwest::header::AUTHORIZATION, &self.token.0)
            .json(payload)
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

    async fn put(&self, signed: &PresignUploadResponse, bytes: Vec<u8>) -> Result<(), DomainError> {
        put_signed(&self.client, signed, bytes).await
    }
}

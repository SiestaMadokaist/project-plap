//! The PLAP api, as an uploader on a **spawned machine** sees it: a worker token it was given, and
//! signed upload urls. No wallet and no login (`PlapUploads` is the one that logs in).

use domain::errors::DomainError;
use dto::resources::uploads::{
    PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse,
};
use pkg::{auth::claims::JWT, types::strings::URL};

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
    // skeleton: nothing reads them until the methods are written
    #[allow(dead_code)]
    client: reqwest::Client,
    #[allow(dead_code)]
    base: URL,
    #[allow(dead_code)]
    token: JWT,
}

impl PlapWorkerUploads {
    /// `client` is used for the uploads too, so it must carry no credentials of its own.
    pub fn new(_client: reqwest::Client, _base: URL, _token: JWT) -> Self {
        todo!("worker uploads: keep the three, nothing else")
    }
}

impl UploadClient for PlapWorkerUploads {
    /// A token has no login. The port still asks for one (`UploadClient::login`, "the presigns do
    /// it by themselves"): see "Open" in `todos/feats/workers-are-slots.md`, where it becomes a
    /// narrower port with no `login` and no unattributed `presign`, since a worker may call
    /// `presign_attributed` only.
    async fn login(&self) -> Result<(), DomainError> {
        todo!("worker uploads: not a thing for a token; drop it from the port (see the doc)")
    }

    /// Refused: a worker has no folder of its own, and the api does not route it for a worker.
    async fn presign(
        &self,
        _payload: &PresignUploadPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        todo!("worker uploads: not a thing for a worker; drop it from the port (see the doc)")
    }

    async fn presign_attributed(
        &self,
        _payload: &PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        todo!("worker uploads: POST /hq/upload/presign/attributed with the token as the Authorization header; 403 is NotAllowed and final")
    }

    async fn put(
        &self,
        _signed: &PresignUploadResponse,
        _bytes: Vec<u8>,
    ) -> Result<(), DomainError> {
        todo!("worker uploads: the same PUT as PlapUploads::put (no api credentials on it)")
    }
}

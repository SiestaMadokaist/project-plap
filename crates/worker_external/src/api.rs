//! The part of the PLAP api this worker uses: log in, and ask for upload urls.

use domain::{errors::DomainError, storage::StoragePrefix};
use dto::{
    resources::{
        login::{ClientAnswer, LoginResponse, ReqChallenge, ServerChallenge},
        uploads::{PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse},
    },
    response::{Response, DTO},
};
use pkg::{
    auth::{attribution::Attribution, claims::JWT},
    types::{
        strings::{Filename, URL},
        time::{Second, Timestamp},
    },
};
use serde::Serialize;

use crate::wallet::Wallet;

/// how long the challenge asks the session to last. Has to stay under the api's
/// `AUTH_SESSION_TTL`, like the frontend's login.
const REQUEST_TTL: Second = Second(3_600);

pub struct PlapApi {
    client: reqwest::Client,
    base: URL,
    wallet: Wallet,
    token: Option<JWT>,
}

fn snippet(text: &str) -> String {
    text.chars().take(200).collect()
}

impl PlapApi {
    pub fn new(client: reqwest::Client, base: URL, wallet: Wallet) -> Self {
        Self {
            client,
            base,
            wallet,
            token: None,
        }
    }

    /// wallet login: ask for a challenge, sign it, trade it for a session token
    pub async fn login(&mut self) -> Result<(), DomainError> {
        let req = ReqChallenge::new(self.wallet.address().clone(), Timestamp::now(), REQUEST_TTL);
        let challenge: ServerChallenge = self.post("/users/challenge", &req, None).await?;
        let client_sign = self.wallet.sign_login(&challenge);
        let answer = ClientAnswer {
            challenge,
            client_sign,
        };
        let login: LoginResponse = self.post("/users/login", &answer, None).await?;
        self.token = Some(login.token);
        Ok(())
    }

    /// An upload into the worker's own folder.
    pub async fn presign(
        &mut self,
        size: u64,
        prefix: StoragePrefix,
        filename: Filename,
    ) -> Result<PresignUploadResponse, DomainError> {
        let payload = PresignUploadPayload {
            size,
            filename,
            prefix,
        };
        self.authorized_presign("/hq/upload/presign", &payload)
            .await
    }

    /// An upload into the folder of the user `who` names, if the api finds the proof good and
    /// fresh. If not, it answers `ValidationError`.
    pub async fn presign_attributed(
        &mut self,
        who: &Attribution,
        size: u64,
        prefix: StoragePrefix,
        filename: Filename,
    ) -> Result<PresignUploadResponse, DomainError> {
        let payload = PresignAttributedPayload {
            username: who.username.clone(),
            issued_at: who.issued_at,
            signature: who.mac.clone(),
            size,
            filename,
            prefix,
        };
        self.authorized_presign("/hq/upload/presign/attributed", &payload)
            .await
    }

    /// An expired session is replaced by logging in again, once.
    async fn authorized_presign<B: Serialize>(
        &mut self,
        path: &str,
        payload: &B,
    ) -> Result<PresignUploadResponse, DomainError> {
        if self.token.is_some() {
            match self.post(path, payload, self.token.as_ref()).await {
                Err(DomainError::NotAllowed(_)) => tracing::info!("session expired, logging in"),
                other => return other,
            }
        }
        self.login().await?;
        self.post(path, payload, self.token.as_ref()).await
    }

    async fn post<B: Serialize, D: DTO>(
        &self,
        path: &str,
        body: &B,
        token: Option<&JWT>,
    ) -> Result<D, DomainError> {
        let mut request = self.client.post(self.base.e(path).0).json(body);
        if let Some(token) = token {
            request = request.header(reqwest::header::AUTHORIZATION, &token.0);
        }
        let response = request
            .send()
            .await
            .map_err(|e| DomainError::HttpConnectionFailed(e.to_string()))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| DomainError::HttpConnectionFailed(e.to_string()))?;
        // the api answers failures in the same envelope, with a non 2xx status
        let reply: Response<D> = serde_json::from_str(&text).map_err(|_| {
            DomainError::HttpError(format!("unexpected answer ({status}): {}", snippet(&text)))
        })?;
        reply.get()
    }
}

/// `PUT` of the file to the url the api signed. Sends the headers that were signed with
/// it, which is also what makes the object public.
pub async fn put(
    client: &reqwest::Client,
    signed: &PresignUploadResponse,
    bytes: Vec<u8>,
) -> Result<(), DomainError> {
    let mut request = client.put(&signed.url);
    for (name, value) in &signed.headers {
        request = request.header(name, value);
    }
    let response = request
        .body(bytes)
        .send()
        .await
        .map_err(|e| DomainError::HttpConnectionFailed(e.to_string()))?;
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

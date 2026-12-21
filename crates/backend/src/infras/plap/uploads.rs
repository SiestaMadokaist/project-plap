//! The PLAP api, as an uploader sees it: wallet login, and signed upload urls.

use std::sync::Mutex;

use domain::errors::DomainError;
use dto::{
    resources::{
        login::{ClientAnswer, LoginResponse, ReqChallenge, ServerChallenge},
        uploads::{PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse},
    },
    response::{Response, DTO},
};
use pkg::{
    auth::claims::JWT,
    types::{
        crypto::{Eth0x, EthPriv},
        strings::URL,
        time::{Second, Timestamp},
    },
};
use serde::Serialize;

use crate::{
    application::ports::clients::uploads::UploadClient,
    infras::authorizer::ecdsa::{eip191, PrivKey},
};

/// how long the challenge asks the session to last. Has to stay under the api's
/// `AUTH_SESSION_TTL`, like the frontend's login.
const REQUEST_TTL: Second = Second(3_600);

pub struct PlapUploads {
    client: reqwest::Client,
    base: URL,
    key: PrivKey,
    address: Eth0x,
    token: Mutex<Option<JWT>>,
}

pub(super) fn snippet(text: &str) -> String {
    text.chars().take(200).collect()
}

pub(super) fn unreachable(e: reqwest::Error) -> DomainError {
    // the url of an upload holds its signature
    DomainError::HttpConnectionFailed(e.without_url().to_string())
}

impl PlapUploads {
    /// `client` is used for the uploads too, so it must carry no credentials of its own
    pub fn new(client: reqwest::Client, base: URL, wallet: &EthPriv) -> Result<Self, DomainError> {
        let invalid = |e: String| DomainError::ValidationError(format!("wallet key: {e}"));
        let key = PrivKey::new(wallet).map_err(|e| invalid(e.to_string()))?;
        let address = key.pubkey().address().map_err(|e| invalid(e.to_string()))?;
        Ok(Self {
            client,
            base,
            key,
            address,
            token: Mutex::new(None),
        })
    }

    pub fn address(&self) -> &Eth0x {
        &self.address
    }

    fn token(&self) -> Option<JWT> {
        self.token.lock().expect("never poisoned").clone()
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
        let response = request.send().await.map_err(unreachable)?;
        let status = response.status();
        let text = response.text().await.map_err(unreachable)?;
        // the api answers failures in the same envelope, with a non 2xx status
        let reply: Response<D> = serde_json::from_str(&text).map_err(|_| {
            DomainError::HttpError(format!("unexpected answer ({status}): {}", snippet(&text)))
        })?;
        reply.get()
    }

    /// An expired session is replaced by logging in again, once.
    async fn authorized<B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<PresignUploadResponse, DomainError> {
        if let Some(token) = self.token() {
            match self.post(path, body, Some(&token)).await {
                Err(DomainError::NotAllowed(_)) => tracing::info!("session expired, logging in"),
                other => return other,
            }
        }
        self.login().await?;
        self.post(path, body, self.token().as_ref()).await
    }
}

impl UploadClient for PlapUploads {
    /// ask for a challenge, sign it, trade it for a session token
    async fn login(&self) -> Result<(), DomainError> {
        let req = ReqChallenge::new(self.address.clone(), Timestamp::now(), REQUEST_TTL);
        let challenge: ServerChallenge = self.post("/users/challenge", &req, None).await?;
        let client_sign = self.key.sign(&eip191(&challenge.sign_message()));
        let answer = ClientAnswer {
            challenge,
            client_sign,
        };
        let login: LoginResponse = self.post("/users/login", &answer, None).await?;
        *self.token.lock().expect("never poisoned") = Some(login.token);
        Ok(())
    }

    async fn presign(
        &self,
        payload: &PresignUploadPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        self.authorized("/hq/upload/presign", payload).await
    }

    async fn presign_attributed(
        &self,
        payload: &PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        self.authorized("/hq/upload/presign/attributed", payload)
            .await
    }

    async fn put(&self, signed: &PresignUploadResponse, bytes: Vec<u8>) -> Result<(), DomainError> {
        put_signed(&self.client, signed, bytes).await
    }
}

/// Sends the headers that were signed with the url, which also makes the object public.
/// `client` must carry no credentials of its own.
pub(super) async fn put_signed(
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

use domain::{commands::transfer::TransferJob, errors::DomainError};
use dto::{
    resources::work::{FinishWorkPayload, FinishWorkResponse, NextWorkResponse},
    response::{Response, DTO},
};
use pkg::{auth::claims::JWT, types::strings::URL};

use crate::application::ports::clients::work::WorkClient;

/// The PLAP api's work routes, with the worker token. As `PlapWorkerUploads`: only the api's own
/// `NotAllowed` is a refusal.
///
/// No `Debug`: it holds the token.
pub struct PlapWorkerWork {
    client: reqwest::Client,
    base: URL,
    token: JWT,
}

impl PlapWorkerWork {
    pub fn new(client: reqwest::Client, base: URL, token: JWT) -> Self {
        Self {
            client,
            base,
            token,
        }
    }

    async fn post<D: DTO>(
        &self,
        path: &str,
        body: Option<&FinishWorkPayload>,
    ) -> Result<D, DomainError> {
        let mut request = self
            .client
            .post(self.base.e(path).0)
            .header(reqwest::header::AUTHORIZATION, &self.token.0);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(unreachable)?;
        let status = response.status();
        let text = response.text().await.map_err(unreachable)?;
        // the text is not quoted in the error: an answer of `next` holds a signed url
        let reply: Response<D> = serde_json::from_str(&text)
            .map_err(|_| DomainError::HttpError(format!("unexpected answer ({status})")))?;
        reply.get()
    }
}

fn unreachable(e: reqwest::Error) -> DomainError {
    DomainError::HttpConnectionFailed(e.without_url().to_string())
}

impl WorkClient for PlapWorkerWork {
    async fn next(&self) -> Result<Option<TransferJob>, DomainError> {
        let response: NextWorkResponse = self.post("/hq/work/next", None).await?;
        Ok(response.job)
    }

    async fn finish(&self, payload: &FinishWorkPayload) -> Result<(), DomainError> {
        let _: FinishWorkResponse = self.post("/hq/work/finish", Some(payload)).await?;
        Ok(())
    }
}

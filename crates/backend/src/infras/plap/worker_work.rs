use domain::{commands::transfer::TransferJob, errors::DomainError};
use dto::resources::work::FinishWorkPayload;
use pkg::{auth::claims::JWT, types::strings::URL};

use crate::application::ports::clients::work::WorkClient;

/// The PLAP api's work routes, with the worker token. As `PlapWorkerUploads`: only the api's own
/// `NotAllowed` is a refusal.
///
/// No `Debug`: it holds the token.
#[allow(dead_code)] // skeleton: nothing reads the fields yet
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
}

impl WorkClient for PlapWorkerWork {
    async fn next(&self) -> Result<Option<TransferJob>, DomainError> {
        todo!("work: POST /hq/work/next")
    }

    async fn finish(&self, _payload: &FinishWorkPayload) -> Result<(), DomainError> {
        todo!("work: POST /hq/work/finish")
    }
}

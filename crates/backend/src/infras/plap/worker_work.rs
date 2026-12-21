use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use domain::{
    commands::job::Job,
    errors::DomainError,
    storage::StoragePath,
    storyboard::workflow::{WorkflowKind, WorkflowName},
};
use dto::{
    resources::{
        work::{FinishWorkPayload, FinishWorkResponse, NextWorkResponse},
        workflows::{WorkflowExpandPayload, WorkflowExpandResponse},
    },
    response::{Response, DTO},
};
use pkg::{auth::claims::JWT, comfy::workflow::template::WorkflowFile, types::strings::URL};
use serde::Serialize;

use crate::application::{
    ports::clients::{work::WorkClient, workflows::WorkflowSource},
    usecases::hq::workflows::parse_workflow,
};

/// how long a workflow is kept before the api is asked again
const WORKFLOW_TTL: Duration = Duration::from_secs(60 * 60);

/// The PLAP api's work routes, with the worker token. As `PlapWorkerUploads`: only the api's own
/// `NotAllowed` is a refusal.
///
/// No `Debug`: it holds the token.
pub struct PlapWorkerWork {
    client: reqwest::Client,
    base: URL,
    token: JWT,
    /// by storage path, with when it was asked for
    workflows: Mutex<HashMap<StoragePath, (Instant, WorkflowFile)>>,
}

impl PlapWorkerWork {
    pub fn new(client: reqwest::Client, base: URL, token: JWT) -> Self {
        Self {
            client,
            base,
            token,
            workflows: Mutex::default(),
        }
    }

    async fn post<B: Serialize, D: DTO>(
        &self,
        path: &str,
        body: Option<&B>,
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
        // not the api's envelope (a gateway error, say): worth asking again. The text is not
        // quoted: an answer of `next` holds a signed url
        let reply: Response<D> = serde_json::from_str(&text).map_err(|_| {
            DomainError::HttpConnectionFailed(format!("unexpected answer ({status})"))
        })?;
        reply.get()
    }
}

fn unreachable(e: reqwest::Error) -> DomainError {
    DomainError::HttpConnectionFailed(e.without_url().to_string())
}

impl WorkClient for PlapWorkerWork {
    async fn next(&self) -> Result<Option<Job>, DomainError> {
        let response: NextWorkResponse = self.post("/hq/work/next", None::<&()>).await?;
        Ok(response.job)
    }

    async fn finish(&self, payload: &FinishWorkPayload) -> Result<(), DomainError> {
        let _: FinishWorkResponse = self.post("/hq/work/finish", Some(payload)).await?;
        Ok(())
    }
}

impl WorkflowSource for PlapWorkerWork {
    async fn workflow(
        &self,
        kind: WorkflowKind,
        name: &WorkflowName,
    ) -> Result<WorkflowFile, DomainError> {
        let path = name.path(kind);
        // a poisoned lock still holds whole entries
        let kept = self
            .workflows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&path)
            .filter(|(at, _)| at.elapsed() < WORKFLOW_TTL)
            .map(|(_, workflow)| workflow.clone());
        if let Some(workflow) = kept {
            return Ok(workflow);
        }
        let payload = WorkflowExpandPayload {
            kind,
            name: name.clone(),
        };
        let response: WorkflowExpandResponse =
            self.post("/workflows/expand", Some(&payload)).await?;
        let workflow = parse_workflow(&path, &response.json)?;
        tracing::info!("work: got the workflow {path}");
        self.workflows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path, (Instant::now(), workflow.clone()));
        Ok(workflow)
    }
}

//! A worker's queue, when it has no AWS keys: rung over the websocket, and polling besides.

use std::{future::Future, path::PathBuf, time::Duration};

use domain::{
    commands::{
        job::{InferenceJob, Job},
        transfer::TransferJob,
    },
    errors::DomainError,
};
use dto::resources::work::FinishWorkPayload;
use pkg::macros::trait_clients;

use crate::{
    application::{
        ports::clients::{
            container::{HasDiffusion, HasDownloader, HasWorkClient, HasWorkflowSource},
            diffusions::PromptId,
            doorbell::{Doorbell, Ring},
            downloader::Downloader,
            work::WorkClient,
        },
        usecases::agent::{command_handler::is_retryable, h_inference::HandleInference},
    },
    trigger::output_listener::Stopped,
};

/// how often a running task is looked at
const PROMPT_POLL: Duration = Duration::from_secs(1);
/// how often `next` is called during a job, to say the box is busy
const BUSY_EVERY: Duration = Duration::from_secs(3 * 60);
/// how many times a download is tried before it is reported failed
const ATTEMPTS: u32 = 3;
const RETRY_AFTER: Duration = Duration::from_secs(5);

trait_clients!(
    WorkQClients,
    HasWorkClient,
    HasDownloader,
    HasDiffusion,
    HasWorkflowSource
);

/// Asks for work on every ring, on every (re)connect, and every `poll` (10 s) besides, and keeps
/// asking until there is none. One job at a time: a download, or one task of a batch.
///
/// A task that can't run now (ComfyUI or the api unreachable) is not finished: it is handed out
/// again. Its images are not this queue's business: the uploader sends what ComfyUI saves.
///
/// While on a job it still calls `next` every few minutes and ignores the answer: that tells
/// the api the box is busy, so it is not reaped.
///
/// A download that fails is tried a few times (it resumes) and then reported to `finish`. A
/// `finish` that doesn't get through is not fatal: the job is handed out again, the file is found
/// in place, and `finish` is sent again.
///
/// It comes back only when the token is refused. An api or network error is logged and waited out.
pub struct WorkQ<'a, C: WorkQClients, D: Doorbell> {
    clients: &'a C,
    doorbell: D,
    /// ComfyUI's `models`
    models_dir: PathBuf,
    poll: Duration,
}

impl<'a, C: WorkQClients, D: Doorbell> WorkQ<'a, C, D> {
    pub fn new(clients: &'a C, doorbell: D, models_dir: PathBuf, poll: Duration) -> Self {
        Self {
            clients,
            doorbell,
            models_dir,
            poll,
        }
    }

    pub async fn run(&mut self) -> Stopped {
        tracing::info!(
            "work: listening, models in {}, polling every {} s",
            self.models_dir.display(),
            self.poll.as_secs()
        );
        let mut why = "start";
        loop {
            if let Some(stopped) = self.drain(why).await {
                return stopped;
            }
            why = tokio::select! {
                ring = self.doorbell.ring() => match ring {
                    Ring::Connected => "socket connected",
                    Ring::Work => "rung",
                },
                () = tokio::time::sleep(self.poll) => "poll",
            };
        }
    }

    /// does jobs until there is none, or something has to be waited out
    async fn drain(&self, why: &str) -> Option<Stopped> {
        loop {
            let job = match self.clients.work_client().next().await {
                Ok(Some(job)) => job,
                Ok(None) => {
                    tracing::info!("work: {why}: nothing to do");
                    return None;
                }
                Err(e) => return refused_or_wait(e),
            };
            let done = match job {
                Job::Transfer(job) => self.transfer(why, job).await,
                Job::Inference(job) => self.inference(why, *job).await,
            };
            let payload = match done {
                Ok(Some(payload)) => payload,
                // to be waited out
                Ok(None) => return None,
                Err(stopped) => return Some(stopped),
            };
            if let Err(e) = self.clients.work_client().finish(&payload).await {
                return refused_or_wait(e);
            }
        }
    }

    async fn transfer(
        &self,
        why: &str,
        job: TransferJob,
    ) -> Result<Option<FinishWorkPayload>, Stopped> {
        // never the url: it is signed
        tracing::info!("work: {why}: downloading {}/{}", job.folder, job.filename);
        let downloaded = self.while_busy(self.download(&job)).await?;
        match &downloaded {
            Ok(bytes) => tracing::info!("work: {} done, {bytes} bytes", job.filename),
            Err(e) => tracing::warn!("work: {} failed: {e}", job.filename),
        }
        Ok(Some(FinishWorkPayload {
            action_id: job.action_id,
            step: 0,
            error: downloaded.err().map(|e| e.to_string()),
        }))
    }

    /// `Ok(None)`: it couldn't run now, and is not to be finished
    async fn inference(
        &self,
        why: &str,
        job: InferenceJob,
    ) -> Result<Option<FinishWorkPayload>, Stopped> {
        let name = format!("task {} of {}", job.step + 1, job.action_id);
        tracing::info!("work: {why}: running {name} as prompt {}", job.prompt_id);
        let id = PromptId(job.prompt_id.clone());
        let task = HandleInference::new(self.clients, id, &job.task, PROMPT_POLL);
        let error = match self.while_busy(task.exec()).await? {
            Ok(()) => {
                tracing::info!("work: {name} done");
                None
            }
            Err(DomainError::NotAllowed(_)) => return Err(Stopped::TokenRefused),
            Err(e) if is_retryable(&e) => {
                tracing::warn!("work: {name} can't run now: {e}");
                return Ok(None);
            }
            Err(e) => {
                tracing::warn!("work: {name} failed: {e}");
                Some(e.to_string())
            }
        };
        Ok(Some(FinishWorkPayload {
            action_id: job.action_id,
            step: job.step,
            error,
        }))
    }

    /// the download, tried a few times
    async fn download(&self, job: &TransferJob) -> Result<u64, DomainError> {
        let mut attempt = 1;
        loop {
            let result = self
                .clients
                .downloader()
                .download(job, &self.models_dir)
                .await;
            match result {
                Err(e) if attempt < ATTEMPTS => {
                    tracing::warn!("{}: {e}, trying again", job.filename);
                    attempt += 1;
                    tokio::time::sleep(RETRY_AFTER).await;
                }
                other => return other,
            }
        }
    }

    /// Runs `job`, saying the box is busy meanwhile. `Err`: the token was refused while it went on
    async fn while_busy<T>(&self, job: impl Future<Output = T>) -> Result<T, Stopped> {
        tokio::pin!(job);
        loop {
            tokio::select! {
                result = &mut job => return Ok(result),
                () = tokio::time::sleep(BUSY_EVERY) => {
                    if let Err(e) = self.clients.work_client().next().await {
                        if let Some(stopped) = refused_or_wait(e) {
                            return Err(stopped);
                        }
                    }
                }
            }
        }
    }
}

/// only a refused token ends the queue: anything else is waited out
fn refused_or_wait(e: DomainError) -> Option<Stopped> {
    match e {
        DomainError::NotAllowed(_) => Some(Stopped::TokenRefused),
        e => {
            tracing::warn!("work: {e}, will ask again");
            None
        }
    }
}

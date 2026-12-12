use std::path::PathBuf;

use domain::{
    commands::{
        command::{ActionId, CommandDomain, CommandStage},
        compute::{ComputeArgs, ComputeRegion},
        network::{LocalArgs, ModelDst, ModelSrc, NetworkArgs, S3Args},
    },
    errors::DomainError,
    storage::{StorageBucket, StoragePath, StoragePrefix},
    storyboard::{prepared::Prepared, storyline::StorylineId, workflow::WorkflowName},
    user::AllowedModel,
};
use dto::{
    resources::{
        commands,
        commands::CpModelPayload,
        computes,
        computes::{ComputeControlPayload, ComputeListPayload},
        inference::{PushInferencePayload, PushInferenceResponse},
        models,
        workflows::{
            UserModelsResponse, WorkflowKind, WorkflowListPayload, WorkflowListResponse,
            WorkflowMetaPayload, WorkflowMetaResponse,
        },
    },
    response::Response,
};
use gloo_net::http::Request;
use pkg::{
    auth::claims::JWT,
    comfy::workflow::template::WorkflowMeta,
    id::InferenceModelId,
    types::{strings::URL, time::Second},
};

#[derive(Clone)]
pub struct PlapApi {
    auth: JWT,
    host: URL,
    /// bucket the `comfyui/…` model tree is listed and copied from
    model_bucket: StorageBucket,
    /// bucket for generated input/output artifacts — not consumed yet, carried
    /// so callers don't have to thread it in later
    #[allow(dead_code)]
    io_bucket: StorageBucket,
}

impl PlapApi {
    pub fn new(
        auth: JWT,
        host: URL,
        model_bucket: StorageBucket,
        io_bucket: StorageBucket,
    ) -> Self {
        Self {
            auth,
            host,
            model_bucket,
            io_bucket,
        }
    }

    pub async fn list_models(
        &self,
        prefix: StoragePrefix,
        recursive: bool,
    ) -> Result<models::GetListResponse, DomainError> {
        let payload = dto::resources::models::GetListPayload { prefix, recursive };
        let url = self.host.e("/models/list");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        let resp = self.send::<models::GetListResponse>(builder).await?;
        resp.get()
    }

    /// The workflows of `kind` a task may name, sorted.
    pub async fn list_workflows(
        &self,
        kind: WorkflowKind,
    ) -> Result<Vec<WorkflowName>, DomainError> {
        let url = self.host.e("/workflows/list");
        let builder = Request::post(&url.0)
            .json(&WorkflowListPayload { kind })
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self
            .send::<WorkflowListResponse>(builder)
            .await?
            .get()?
            .workflows)
    }

    /// The model slots of the workflow `name` of `kind`, one of those `list_workflows` gives.
    pub async fn workflow_meta(
        &self,
        kind: WorkflowKind,
        name: WorkflowName,
    ) -> Result<WorkflowMeta, DomainError> {
        let url = self.host.e("/workflows/meta");
        let builder = Request::post(&url.0)
            .json(&WorkflowMetaPayload { kind, name })
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self.send::<WorkflowMetaResponse>(builder).await?.get()?.0)
    }

    /// The models the logged-in user may run.
    pub async fn user_models(&self) -> Result<Vec<AllowedModel>, DomainError> {
        let url = self.host.e("/users/models");
        let builder = Request::post(&url.0)
            .build()
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self
            .send::<UserModelsResponse>(builder)
            .await?
            .get()?
            .models)
    }

    /// Queue an s3 -> localhost copy of `src` (a key relative to the model
    /// storage prefix) into `models/<src>`. Returns the queued command.
    pub async fn cp_model(&self, src: StoragePath) -> Result<CommandDomain, DomainError> {
        let dst = format!("models/{}", src.0);

        // deterministic id: re-queuing the same object overwrites its command
        // rather than piling up duplicates.
        let action_id = ActionId(format!("Network-{}", src.0));
        let payload = CpModelPayload {
            action_id,
            priority: js_sys::Date::now() as u64,
            args: NetworkArgs::new(
                ModelSrc::S3(S3Args {
                    bucket: self.model_bucket.clone(),
                    path: src,
                }),
                ModelDst::Local(LocalArgs {
                    forward: false,
                    path: PathBuf::from(dst),
                }),
            ),
        };

        let url = self.host.e("/agents/command/cp");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        let resp = self
            .send::<dto::resources::commands::CpModelResponse>(builder)
            .await?
            .get()?;
        Ok(resp.command)
    }

    /// Queue the fixed `bootstraps/ -> models/` prefix copy — the comfyui
    /// runtime configs the agent needs alongside the models. Unlike [`Self::cp_model`]
    /// the destination stays flat at `models/` (not `models/bootstraps/`).
    pub async fn cp_bootstraps(&self) -> Result<CommandDomain, DomainError> {
        let payload = CpModelPayload {
            action_id: ActionId("Network-bootstraps/".into()),
            priority: js_sys::Date::now() as u64,
            args: NetworkArgs::new(
                ModelSrc::S3(S3Args {
                    bucket: self.model_bucket.clone(),
                    path: StoragePath("bootstraps/".into()),
                }),
                ModelDst::Local(LocalArgs {
                    forward: false,
                    path: PathBuf::from("models/"),
                }),
            ),
        };

        let url = self.host.e("/agents/command/cp");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        let resp = self
            .send::<dto::resources::commands::CpModelResponse>(builder)
            .await?
            .get()?;
        Ok(resp.command)
    }

    /// Queue a civitai -> localhost download of model version `id`. `forward: true`
    /// tells the agent to push the file on to its own storage after fetching, so
    /// the destination path is a placeholder.
    pub async fn cp_civitai(&self, id: u32) -> Result<CommandDomain, DomainError> {
        let payload = CpModelPayload {
            action_id: ActionId(format!("Network-civitai-{id}")),
            priority: js_sys::Date::now() as u64,
            args: NetworkArgs::new(
                ModelSrc::Civitai(InferenceModelId(id)),
                ModelDst::Local(LocalArgs {
                    forward: true,
                    path: PathBuf::from("_"),
                }),
            ),
        };

        let url = self.host.e("/agents/command/cp");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        let resp = self
            .send::<dto::resources::commands::CpModelResponse>(builder)
            .await?
            .get()?;
        Ok(resp.command)
    }

    /// Generate one scene of `storyline`: queued as a command, or for I2V sent
    /// straight to the server (see [`PushInferenceResponse`]).
    pub async fn generate(
        &self,
        storyline: &StorylineId,
        task: Prepared,
    ) -> Result<PushInferenceResponse, DomainError> {
        let now = js_sys::Date::now() as u64;
        // unique per request, so generating a scene again queues another command
        let action_id = ActionId(format!(
            "Inference-{}-{}-{now}",
            storyline.theme, storyline.name
        ));
        let payload = PushInferencePayload {
            action_id,
            tasks: vec![task],
            priority: now,
        };
        let url = self.host.e("/agents/command/generate");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<PushInferenceResponse>(builder).await?.get()
    }

    /// Drop one queued command by its `action_id`.
    pub async fn delete_command(&self, action_id: ActionId) -> Result<(), DomainError> {
        let payload = commands::DeletePayload { action_id };
        let url = self.host.e("/agents/command/delete");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<commands::GetListResponse>(builder)
            .await?
            .get()?;
        Ok(())
    }

    /// List agent commands currently in the queue (stage `in_progress`).
    pub async fn list_taskqueue(&self) -> Result<commands::GetListResponse, DomainError> {
        let payload = commands::GetListPayload {
            stage: CommandStage::InProgress,
            limit: 100,
        };
        let url = self.host.e("/agents/command/list");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<commands::GetListResponse>(builder).await?.get()
    }

    /// Fetch a preview for one collapsed entry: presigned urls for its image
    /// sample siblings, the raw text of its json sibling, and a presigned
    /// download url for the model file. Any part may be empty.
    ///
    /// Image / json links are short-lived (just long enough to open the modal);
    /// the model download link lasts a day.
    pub async fn preview(
        &self,
        images: Vec<StoragePath>,
        json: Option<StoragePath>,
        safetensors: Option<StoragePath>,
    ) -> Result<models::PreviewResponse, DomainError> {
        const PREVIEW_TTL: Second = Second(300);
        const MODEL_TTL: Second = Second(86_400);
        let target = |ttl: Second| move |path| models::PreviewTarget { path, ttl };
        let payload = models::PreviewPayload {
            images: images.into_iter().map(target(PREVIEW_TTL)).collect(),
            json: json.map(target(PREVIEW_TTL)),
            safetensors: safetensors.map(target(MODEL_TTL)),
        };
        let url = self.host.e("/models/preview");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<models::PreviewResponse>(builder).await?.get()
    }

    /// Launch a new compute instance using the caller's launch config for `region`.
    /// `spot: true` requests spot capacity; `false` launches on-demand.
    pub async fn launch_compute(
        &self,
        spot: bool,
        region: ComputeRegion,
    ) -> Result<computes::ComputeDTO, DomainError> {
        let payload = computes::LaunchPayload { spot, region };
        let url = self.host.e("/hq/instance/launch");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<computes::ComputeDTO>(builder).await?.get()
    }

    /// List compute instances visible in `region`.
    pub async fn list_compute(
        &self,
        region: ComputeRegion,
    ) -> Result<computes::ComputeListResponse, DomainError> {
        let payload = ComputeListPayload { region };
        let url = self.host.e("/hq/instance/list");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<computes::ComputeListResponse>(builder)
            .await?
            .get()
    }

    /// Send a start/stop/reboot/terminate command to one compute instance.
    pub async fn control_compute(
        &self,
        args: ComputeArgs,
    ) -> Result<computes::ComputeDTO, DomainError> {
        let payload = ComputeControlPayload(args);
        let url = self.host.e("/hq/instance/control");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<computes::ComputeDTO>(builder).await?.get()
    }

    async fn send<D: dto::response::DTO>(&self, req: Request) -> Result<Response<D>, DomainError> {
        req.headers().set("Authorization", &self.auth.0);
        let resp: Response<D> = req
            .send()
            .await
            .map_err(|x| DomainError::HttpConnectionFailed(x.to_string()))?
            .json()
            .await
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(resp)
    }
}

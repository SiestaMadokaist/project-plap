use std::path::PathBuf;

use domain::{
    commands::{
        command::{ActionId, CommandDomain, CommandStage},
        compute::{ComputeCommand, ComputeInstanceID},
        network::{LocalArgs, ModelDst, ModelSrc, NetworkArgs, S3Args},
    },
    errors::DomainError,
    saved_model::{SavedModel, SavedModelId},
    storage::{StorageBucket, StoragePath, StoragePrefix},
    storyboard::{prepared::Prepared, storyline::StorylineId, workflow::WorkflowName},
    user::AllowedModel,
};
use dto::{
    resources::{
        billing::BillResponse,
        commands,
        commands::CpModelPayload,
        computes,
        inference::{
            CallInferencePayload, CallInferenceResponse, QueueInferencePayload,
            QueueInferenceResponse,
        },
        models,
        saved_models::{
            AddSavedModelPayload, AddSavedModelResponse, DeleteSavedModelPayload,
            ListSavedModelsResponse,
        },
        workers::{
            InitWorkerPayload, ListDashMachinesResponse, ListWorkerResponse, RenewWorkerPayload,
            ResetWorkerPayload, ResetWorkerResponse, WorkerLeaseResponse,
        },
        workflows::{
            UserModelsResponse, WorkflowKind, WorkflowListPayload, WorkflowListResponse,
            WorkflowMetaPayload, WorkflowMetaResponse,
        },
    },
    response::{Placeholder, Response},
};
use gloo_net::http::Request;
use pkg::{
    auth::claims::JWT,
    comfy::workflow::template::WorkflowMeta,
    id::InferenceModelId,
    types::{strings::URL, time::Second},
};

/// The model storage prefix holding what the agent needs alongside the models.
pub const BOOTSTRAP_PREFIX: &str = "setup/minimax/";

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

    /// Queue the fixed [`BOOTSTRAP_PREFIX`] `-> models/` copy — the comfyui
    /// runtime configs the agent needs alongside the models. Unlike [`Self::cp_model`]
    /// the destination stays flat at `models/`, without the prefix.
    pub async fn cp_bootstraps(&self) -> Result<CommandDomain, DomainError> {
        let payload = CpModelPayload {
            action_id: ActionId(format!("Network-{BOOTSTRAP_PREFIX}")),
            priority: js_sys::Date::now() as u64,
            args: NetworkArgs::new(
                ModelSrc::S3(S3Args {
                    bucket: self.model_bucket.clone(),
                    path: StoragePath(BOOTSTRAP_PREFIX.into()),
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

    /// Queue scenes of `storyline` as one command, for the worker to run in order.
    pub async fn queue(
        &self,
        storyline: &StorylineId,
        tasks: Vec<Prepared>,
    ) -> Result<QueueInferenceResponse, DomainError> {
        let now = js_sys::Date::now() as u64;
        // unique per request, so generating a scene again queues another command
        let action_id = ActionId(format!(
            "Inference-{}-{}-{now}",
            storyline.theme, storyline.name
        ));
        let payload = QueueInferencePayload {
            action_id,
            tasks,
            priority: now,
        };
        let url = self.host.e("/agents/command/push/queue");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<QueueInferenceResponse>(builder).await?.get()
    }

    /// Send tasks straight to the GPU server: no queue, no command. The reply has
    /// one prompt id per task.
    pub async fn call(&self, tasks: Vec<Prepared>) -> Result<CallInferenceResponse, DomainError> {
        let payload = CallInferencePayload { tasks };
        let url = self.host.e("/agents/command/push/call");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<CallInferenceResponse>(builder).await?.get()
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

    /// Launch a new compute instance. `instance_type` is one the backend allows
    /// (`None` takes the template's own); `spot` requests spot capacity.
    pub async fn spawn_compute(
        &self,
        instance_type: Option<String>,
        spot: bool,
    ) -> Result<computes::ComputeDTO, DomainError> {
        let payload = computes::SpawnPayload {
            instance_type,
            spot,
        };
        let url = self.host.e("/hq/compute/spawn");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<computes::ComputeDTO>(builder).await?.get()
    }

    /// The month's AWS bill. **Owner only** (`User::is_owner`): anyone else gets `NotAllowed`, which
    /// the page takes as "not for you" and shows nothing. Answers from the server's cache of up to
    /// a day, so calling it on every open of the page is the intended use and costs nothing.
    pub async fn bill(&self) -> Result<BillResponse, DomainError> {
        let url = self.host.e("/hq/billing");
        let builder = Request::post(&url.0)
            .build()
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<BillResponse>(builder).await?.get()
    }

    /// List the compute instances.
    pub async fn list_compute(&self) -> Result<computes::ComputeListResponse, DomainError> {
        let url = self.host.e("/hq/compute/list");
        let builder = Request::post(&url.0)
            .json(&computes::InstanceListPayload::default())
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<computes::ComputeListResponse>(builder)
            .await?
            .get()
    }

    /// Send a start/stop/reboot/terminate command to one compute instance.
    pub async fn control_compute(
        &self,
        instance_id: ComputeInstanceID,
        command: ComputeCommand,
    ) -> Result<computes::ComputeDTO, DomainError> {
        let payload = computes::InstanceControlPayload {
            instance_id,
            command,
        };
        let url = self.host.e("/hq/compute/control");
        let builder = Request::post(&url.0)
            .json(&payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<computes::ComputeDTO>(builder).await?.get()
    }

    /// The caller's saved models, by name.
    pub async fn list_saved_models(&self) -> Result<Vec<SavedModel>, DomainError> {
        let url = self.host.e("/hq/models/saved/list");
        let request = Request::get(&url.0)
            .build()
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self
            .send::<ListSavedModelsResponse>(request)
            .await?
            .get()?
            .models)
    }

    /// Saves a model for the caller, as its vendor describes it.
    /// `family`: `None` keeps what it had, or takes the guess.
    pub async fn add_saved_model(
        &self,
        id: SavedModelId,
        family: Option<String>,
    ) -> Result<SavedModel, DomainError> {
        let url = self.host.e("/hq/models/saved/add");
        let request = Request::post(&url.0)
            .json(&AddSavedModelPayload { id, family })
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self
            .send::<AddSavedModelResponse>(request)
            .await?
            .get()?
            .model)
    }

    /// Forgets a saved model. No file is deleted.
    pub async fn delete_saved_model(&self, id: SavedModelId) -> Result<(), DomainError> {
        let url = self.host.e("/hq/models/saved/delete");
        let request = Request::delete(&url.0)
            .json(&DeleteSavedModelPayload { id })
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<Placeholder>(request).await?.get()?;
        Ok(())
    }

    /// The running dash machines.
    pub async fn list_dash_machines(&self) -> Result<ListDashMachinesResponse, DomainError> {
        let url = self.host.e("/hq/workers/dash/instances");
        let request = Request::get(&url.0)
            .build()
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<ListDashMachinesResponse>(request).await?.get()
    }

    /// Every worker slot.
    pub async fn list_workers(&self) -> Result<ListWorkerResponse, DomainError> {
        let url = self.host.e("/hq/workers/list");
        let request = Request::post(&url.0)
            .build()
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<ListWorkerResponse>(request).await?.get()
    }

    /// Claims a slot and sets the machine up as its worker.
    pub async fn init_worker(
        &self,
        payload: &InitWorkerPayload,
    ) -> Result<WorkerLeaseResponse, DomainError> {
        let url = self.host.e("/hq/workers/init");
        let request = Request::post(&url.0)
            .json(payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<WorkerLeaseResponse>(request).await?.get()
    }

    /// A new token and lifetime for the machine of a held slot.
    pub async fn renew_worker(
        &self,
        payload: &RenewWorkerPayload,
    ) -> Result<WorkerLeaseResponse, DomainError> {
        let url = self.host.e("/hq/workers/renew");
        let request = Request::post(&url.0)
            .json(payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<WorkerLeaseResponse>(request).await?.get()
    }

    /// Frees one held slot. The machine itself is left running.
    pub async fn reset_worker(
        &self,
        payload: &ResetWorkerPayload,
    ) -> Result<ResetWorkerResponse, DomainError> {
        let url = self.host.e("/hq/workers/reset");
        let request = Request::post(&url.0)
            .json(payload)
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<ResetWorkerResponse>(request).await?.get()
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

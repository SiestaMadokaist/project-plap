use std::collections::HashMap;

use domain::{
    commands::command::CommandDomain,
    ctx::Context,
    errors::DomainError,
    storage::StoragePath,
    storyboard::{inference::InferenceArgs, prepared::Prepared},
    user::User,
};
use dto::resources::{
    inference::{PushInferencePayload, PushInferenceResponse},
    workflows::WorkflowKind,
};
use pkg::{
    comfy::workflow::template::WorkflowFile,
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::{
        attribution::AttributionSigner,
        container::{HasAttributionSigner, HasDiffusion, HasModelStorage, HasOutputStorage},
        diffusions::PromptId,
        storage::StorageClient,
    },
    repository::{
        agent_command::AgentCommandRepository,
        container::{HasAgentCommand, HasUser},
        user::UserRepository,
    },
    usecase::UsecaseAPI,
};
use crate::application::usecases::hq::workflows::{assert_models, parse_workflow, workflow_path};

trait_repos!(PushInferenceRepos, HasAgentCommand, HasUser);
trait_clients!(
    PushInferenceClients,
    HasDiffusion,
    HasModelStorage,
    HasOutputStorage,
    HasAttributionSigner
);

/// What a request asks for, which decides where it goes.
enum Batch {
    /// text to image: queued, for the worker
    Queued,
    /// i2v: sent straight to the i2v server
    Direct,
}

/// Starts a batch of inference tasks: image tasks join the agent queue, i2v tasks are sent
/// directly to the i2v server.
pub struct PushInferenceSvc<'a, R: PushInferenceRepos, C: PushInferenceClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: PushInferencePayload,
    now: Timestamp,
}

impl<'a, R: PushInferenceRepos, C: PushInferenceClients> PushInferenceSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: PushInferencePayload,
        now: Timestamp,
    ) -> Self {
        Self {
            repos,
            clients,
            ctx,
            payload,
            now,
        }
    }

    /// A batch is all of one kind: they don't go to the same place.
    fn batch(&self) -> Result<Batch, DomainError> {
        let tasks = &self.payload.tasks;
        let video = tasks
            .iter()
            .filter(|task| matches!(task.args, InferenceArgs::LTX(_)))
            .count();
        match video {
            0 => Ok(Batch::Queued),
            n if n == tasks.len() => Ok(Batch::Direct),
            _ => Err(DomainError::ValidationError(
                "a batch is either all text to image or all i2v".into(),
            )),
        }
    }

    async fn user(&self) -> Result<User, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        Ok(self.repos.user().get(&auth.username).await?)
    }

    /// The workflow of every task, read once each, after checking that each names a workflow
    /// of `kind` and picks, for every model slot, one of the user's models that fits it.
    /// Nothing else is read or sent before all of them pass.
    async fn checked_workflows(
        &self,
        kind: WorkflowKind,
        user: &User,
    ) -> Result<Vec<(Prepared, WorkflowFile)>, DomainError> {
        let mut paths = Vec::new();
        for task in &self.payload.tasks {
            self.assert_own_image(task)?;
            paths.push(workflow_path(kind, task.workflow.as_ref())?);
        }
        let mut workflows: HashMap<StoragePath, WorkflowFile> = HashMap::new();
        for path in &paths {
            if !workflows.contains_key(path) {
                let workflow = self.read_workflow(path).await?;
                workflows.insert(path.clone(), workflow);
            }
        }
        let mut checked = Vec::new();
        for (task, path) in self.payload.tasks.iter().zip(&paths) {
            let workflow = &workflows[path];
            assert_models(user, &workflow.meta, &task.models)?;
            checked.push((task.clone(), workflow.clone()));
        }
        Ok(checked)
    }

    async fn queue(&self) -> Result<PushInferenceResponse, DomainError> {
        let user = self.user().await?;
        // the worker reads the workflows again when it runs them
        let tasks = self
            .checked_workflows(WorkflowKind::T2i, &user)
            .await?
            .into_iter()
            .map(|(task, _)| task)
            .collect();
        let command = CommandDomain::inference(
            self.payload.action_id.clone(),
            tasks,
            self.payload.priority,
            self.now,
        )?;
        self.repos
            .agent_command()
            .insert_new(command.clone())
            .await?;
        Ok(PushInferenceResponse {
            command: Some(command),
            prompt_ids: vec![],
        })
    }

    /// The image of an i2v task is fetched by the i2v server's client, so it has to be one
    /// of ours: anything else would have the api fetch whatever address it was given.
    fn assert_own_image(&self, task: &Prepared) -> Result<(), DomainError> {
        let InferenceArgs::LTX(args) = &task.args else {
            return Ok(());
        };
        let image = args
            .image_ref
            .as_ref()
            .ok_or_else(|| DomainError::ValidationError("i2v needs an image_ref".into()))?;
        let own = self
            .clients
            .output_storage()
            .public_url(&StoragePath(String::new()));
        // `..` could walk out of our folder
        if !image.0.starts_with(&own) || image.0.contains("..") {
            return Err(DomainError::ValidationError(
                "image_ref must be a file of the output storage".into(),
            ));
        }
        Ok(())
    }

    async fn read_workflow(&self, path: &StoragePath) -> Result<WorkflowFile, DomainError> {
        let json = self
            .clients
            .model_storage()
            .read(path)
            .await
            .inspect_err(|_| tracing::error!("failed to read {path}"))?;
        parse_workflow(path, &json)
    }

    /// Every task is sent as it is read, so a failure in the middle leaves the earlier ones
    /// running: they can't be taken back.
    async fn send_i2v(&self) -> Result<PushInferenceResponse, DomainError> {
        let user = self.user().await?;
        let checked = self.checked_workflows(WorkflowKind::I2v, &user).await?;
        let diffusion = self.clients.diffusion();
        let signer = self.clients.attribution_signer();
        let mut prompt_ids = Vec::new();
        for (task, mut workflow) in checked {
            // The file ComfyUI saves is named after proof that this user asked for it, which
            // the worker that uploads it hands back, so the file ends up in their folder.
            let stem = signer.sign(&user.username, self.now).file_stem();
            workflow
                .nodes
                .set_video_file_stem(&stem)
                .map_err(|missing| {
                    DomainError::ValidationError(format!(
                        "the i2v workflow has no {} node",
                        missing.0
                    ))
                })?;
            let id = PromptId(uuid::Uuid::new_v4().to_string());
            diffusion.submit(&id, &task, &workflow).await?;
            prompt_ids.push(id.0);
        }
        Ok(PushInferenceResponse {
            command: None,
            prompt_ids,
        })
    }
}

impl<R: PushInferenceRepos, C: PushInferenceClients> UsecaseAPI<PushInferenceResponse>
    for PushInferenceSvc<'_, R, C>
{
    async fn exec(&self) -> Result<PushInferenceResponse, DomainError> {
        match self.batch()? {
            Batch::Queued => self.queue().await,
            Batch::Direct => self.send_i2v().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::Arc};

    use domain::{
        commands::command::{Action, ActionId},
        storyboard::{
            inference::{I2V, T2I},
            workflow::{WorkflowKind, WorkflowName},
        },
        user::AllowedModel,
    };
    use pkg::{
        auth::claims::{AuthClaims, Username},
        comfy::workflow::{api::PromptNodes, template::Loader},
        id::{TraceFlag, TraceId},
        prompt::{base::Compiled, evaluated::Evaluated},
        types::{
            crypto::Eth0x,
            strings::URL,
            time::Second,
            unit::{Counter, Index0, Px},
        },
    };

    use super::*;
    use crate::{
        application::ports::{
            clients::{
                diffusions::{DiffusionClient, MockDiffusionClient},
                storage::MockStorageClient,
            },
            repository::{
                agent_command::MockAgentCommandRepository, error::RepositoryError,
                user::MockUserRepository,
            },
        },
        infras::attribution::HmacAttribution,
    };

    const T2I_SAMPLE: &str = include_str!(
        "../../../../../../../samples/inputs/jsons/infras/comfyui/workflows/t2i-anima.json"
    );
    const LTX_SAMPLE: &str = include_str!(
        "../../../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-ltx.json"
    );
    /// where the tasks find them, as `/workflows/list` gives them
    const T2I: &str = "workflows/t2i/portrait.json";
    const LTX: &str = "workflows/i2v/ltx.json";

    /// a workflow, by the name a task gives it
    fn workflow(name: &str) -> WorkflowName {
        WorkflowName(name.into())
    }
    const OWN: &str = "https://s3.example/bucket/outputs/";

    struct MockRepos {
        agent_command: MockAgentCommandRepository,
        user: MockUserRepository,
    }

    impl HasAgentCommand for MockRepos {
        type AgentCommand = MockAgentCommandRepository;
        fn agent_command(&self) -> &Self::AgentCommand {
            &self.agent_command
        }
    }

    impl HasUser for MockRepos {
        type User = MockUserRepository;
        fn user(&self) -> &Self::User {
            &self.user
        }
    }

    struct Clients {
        diffusion: Arc<MockDiffusionClient>,
        model: MockStorageClient,
        output: MockStorageClient,
        signer: HmacAttribution,
    }

    fn signer() -> HmacAttribution {
        HmacAttribution::new("a-secret-of-some-length").unwrap()
    }

    impl Clients {
        /// The model storage holds the two sample workflows; nothing is sent anywhere.
        fn with_workflows() -> Self {
            let mut model = MockStorageClient::new();
            model.expect_read().returning(|path| match path.0.as_str() {
                T2I => Ok(T2I_SAMPLE.into()),
                LTX => Ok(LTX_SAMPLE.into()),
                _ => Err(DomainError::NotFound),
            });
            let mut output = MockStorageClient::new();
            output
                .expect_public_url()
                .returning(|path| format!("{OWN}{}", path.0));
            Self {
                diffusion: Arc::new(MockDiffusionClient::new()),
                model,
                output,
                signer: signer(),
            }
        }

        /// clients that panic if they are used
        fn unused() -> Self {
            Self {
                diffusion: Arc::new(MockDiffusionClient::new()),
                model: MockStorageClient::new(),
                output: MockStorageClient::new(),
                signer: signer(),
            }
        }
    }

    impl HasDiffusion for Clients {
        fn diffusion(&self) -> Box<dyn DiffusionClient> {
            Box::new(self.diffusion.clone())
        }
    }

    impl HasModelStorage for Clients {
        type ModelStorage = MockStorageClient;
        fn model_storage(&self) -> &Self::ModelStorage {
            &self.model
        }
    }

    impl HasOutputStorage for Clients {
        type OutputStorage = MockStorageClient;
        fn output_storage(&self) -> &Self::OutputStorage {
            &self.output
        }
    }

    impl HasAttributionSigner for Clients {
        type Signer = HmacAttribution;
        fn attribution_signer(&self) -> &Self::Signer {
            &self.signer
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn alice() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    fn allowed(file: &str, loader: Loader, family: &str) -> AllowedModel {
        AllowedModel {
            file: file.into(),
            loader,
            family: family.into(),
        }
    }

    /// alice may run one anima diffusion model, one LTX checkpoint and one SDXL checkpoint
    fn user() -> User {
        User {
            username: Username("alice".into()),
            activated_at: Some(Timestamp(1)),
            address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
            created_at: Timestamp(1),
            last_login: None,
            models: vec![
                allowed("anima.safetensors", Loader::Unet, "anima"),
                allowed("ltx.safetensors", Loader::Checkpoint, "ltx"),
                allowed("sdxl.safetensors", Loader::Checkpoint, "sdxl"),
            ],
        }
    }

    /// repos where alice is `found`, and the queue is `agent_command`
    fn repos(found: Option<User>, agent_command: MockAgentCommandRepository) -> MockRepos {
        let mut user = MockUserRepository::new();
        user.expect_get()
            .withf(|id| id.0 == "alice")
            .returning(move |id| {
                found
                    .clone()
                    .ok_or_else(|| RepositoryError::NotFound(id.clone()))
            });
        MockRepos {
            agent_command,
            user,
        }
    }

    fn unused_queue() -> MockAgentCommandRepository {
        let mut queue = MockAgentCommandRepository::new();
        queue.expect_insert_new().never();
        queue
    }

    fn picked(slot: &str, file: &str) -> BTreeMap<String, String> {
        BTreeMap::from([(slot.to_string(), file.to_string())])
    }

    fn t2i_task(model: &str) -> Prepared {
        Prepared {
            workflow: Some(workflow("portrait")),
            models: picked("image", model),
            evaluated: Evaluated::new(Compiled("a scene".into())),
            args: InferenceArgs::Anima(T2I {
                height: Px(512),
                width: Px(512),
                n: Counter(1),
                step: Counter(1),
                image_ref: None,
            }),
        }
    }

    fn i2v_task_from(image: Option<&str>) -> Prepared {
        Prepared {
            workflow: Some(workflow("ltx")),
            models: picked("video", "ltx.safetensors"),
            evaluated: Evaluated::new(Compiled("a scene".into())),
            args: InferenceArgs::LTX(I2V {
                duration: Second(10),
                fps: Counter(20),
                image_ref: image.map(|url| URL(url.into())),
            }),
        }
    }

    fn i2v_task() -> Prepared {
        i2v_task_from(Some(&format!("{OWN}alice/2026-12-06/video/photo.png")))
    }

    async fn exec(
        repos: &MockRepos,
        clients: &Clients,
        ctx: &Context,
        tasks: Vec<Prepared>,
    ) -> Result<PushInferenceResponse, DomainError> {
        let payload = PushInferencePayload {
            action_id: ActionId("action".into()),
            tasks,
            priority: 1,
        };
        PushInferenceSvc::new(repos, clients, ctx, payload, Timestamp(100))
            .exec()
            .await
    }

    // --- text to image: the queue

    #[tokio::test]
    async fn queues_one_step_per_task_with_the_picked_models() -> Result<(), DomainError> {
        let mut queue = MockAgentCommandRepository::new();
        queue
            .expect_insert_new()
            .once()
            .withf(|command| match &command.action {
                Action::InferenceT2I(args) => {
                    args.tasks.len() == 2
                        && args
                            .tasks
                            .iter()
                            .all(|t| t.models == picked("image", "anima.safetensors"))
                }
                _ => false,
            })
            .returning(|command| Ok(command.action_id));
        let repos = repos(Some(user()), queue);
        let tasks = vec![t2i_task("anima.safetensors"), t2i_task("anima.safetensors")];
        let sent = exec(&repos, &Clients::with_workflows(), &alice(), tasks).await?;
        let command = sent.command.expect("queued");
        assert!(sent.prompt_ids.is_empty());
        let value = serde_json::to_value(&command)?;
        assert_eq!(value["progress"]["total"], serde_json::json!(Index0(2)));
        assert_eq!(command.created_at, Timestamp(100));
        Ok(())
    }

    #[tokio::test]
    async fn a_pick_she_may_not_run_in_that_slot_is_refused_before_queueing() {
        let cases = [
            // hers, but a checkpoint of another family, for a diffusion model slot
            ("sdxl.safetensors", true),
            // not one of hers
            ("someone-elses.safetensors", true),
        ];
        for (model, not_allowed) in cases {
            let repos = repos(Some(user()), unused_queue());
            let result = exec(
                &repos,
                &Clients::with_workflows(),
                &alice(),
                vec![t2i_task(model)],
            )
            .await;
            assert_eq!(
                matches!(result, Err(DomainError::NotAllowed(_))),
                not_allowed,
                "{model}"
            );
        }
        // no pick at all, or a pick for a slot the workflow doesn't have
        let mut unpicked = t2i_task("anima.safetensors");
        unpicked.models.clear();
        let mut extra = t2i_task("anima.safetensors");
        extra
            .models
            .insert("video".into(), "ltx.safetensors".into());
        for task in [unpicked, extra] {
            let repos = repos(Some(user()), unused_queue());
            let result = exec(&repos, &Clients::with_workflows(), &alice(), vec![task]).await;
            assert!(matches!(result, Err(DomainError::ValidationError(_))));
        }
    }

    #[tokio::test]
    async fn a_t2i_task_must_name_a_workflow() {
        let mut task = t2i_task("anima.safetensors");
        task.workflow = None;
        // no storage expectations: nothing may be read
        let repos = repos(Some(user()), unused_queue());
        let result = exec(&repos, &Clients::unused(), &alice(), vec![task]).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn a_t2i_task_runs_its_workflow_from_the_t2i_folder() {
        // the same name in the other kind's folder is another file: the task asks for t2i's
        let mut task = t2i_task("anima.safetensors");
        task.workflow = Some(workflow("ltx"));
        let repos = repos(Some(user()), unused_queue());
        // the storage has portrait.json and ltx.json, but under workflows/t2i/ only the first
        let result = exec(&repos, &Clients::with_workflows(), &alice(), vec![task]).await;
        assert!(matches!(result, Err(DomainError::NotFound)), "{result:?}");
    }

    #[tokio::test]
    async fn a_workflow_without_its_meta_is_refused() {
        let mut clients = Clients::unused();
        let bare = serde_json::to_string(
            &serde_json::from_str::<serde_json::Value>(T2I_SAMPLE).unwrap()["nodes"],
        )
        .unwrap();
        clients
            .model
            .expect_read()
            .returning(move |_| Ok(bare.clone()));
        let repos = repos(Some(user()), unused_queue());
        let result = exec(
            &repos,
            &clients,
            &alice(),
            vec![t2i_task("anima.safetensors")],
        )
        .await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn rejects_empty_tasks() {
        let repos = repos(Some(user()), unused_queue());
        let result = exec(&repos, &Clients::unused(), &alice(), vec![]).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn a_guest_cannot_queue() {
        let repos = MockRepos {
            agent_command: unused_queue(),
            user: MockUserRepository::new(),
        };
        let guest = Context::guest(trace_id());
        let result = exec(
            &repos,
            &Clients::unused(),
            &guest,
            vec![t2i_task("anima.safetensors")],
        )
        .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn an_unknown_user_cannot_queue() {
        let repos = repos(None, unused_queue());
        let result = exec(
            &repos,
            &Clients::unused(),
            &alice(),
            vec![t2i_task("anima.safetensors")],
        )
        .await;
        assert!(matches!(result, Err(DomainError::NotFound)));
    }

    #[tokio::test]
    async fn taken_action_id_is_a_conflict() {
        let mut queue = MockAgentCommandRepository::new();
        queue
            .expect_insert_new()
            .returning(|_| Err(RepositoryError::Conflict("taken".into())));
        let repos = repos(Some(user()), queue);
        let result = exec(
            &repos,
            &Clients::with_workflows(),
            &alice(),
            vec![t2i_task("anima.safetensors")],
        )
        .await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }

    // --- i2v: sent directly

    /// The video is saved under a name that proves alice asked for it, in the folder the
    /// template already used.
    fn saved_as_alice(workflow: &PromptNodes) -> bool {
        let saved = serde_json::to_value(workflow).unwrap()["75"]["inputs"]["filename_prefix"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_default();
        let comfy_saved = format!("{saved}_00001_.mp4");
        pkg::auth::attribution::Attribution::from_file_name(&comfy_saved).is_some_and(|proof| {
            saved.starts_with("video/")
                && proof.username.0 == "alice"
                && proof.issued_at == Timestamp(100)
                && signer().verify(&proof)
        })
    }

    #[tokio::test]
    async fn i2v_is_sent_to_the_server_not_queued() -> Result<(), DomainError> {
        let repos = repos(Some(user()), unused_queue());
        let mut clients = Clients::with_workflows();
        let mut diffusion = MockDiffusionClient::new();
        diffusion
            .expect_submit()
            .times(2)
            .withf(|id, task, workflow| {
                uuid::Uuid::parse_str(&id.0).is_ok()
                    && task.models == picked("video", "ltx.safetensors")
                    && task.workflow.as_ref().map(|w| w.path(WorkflowKind::I2v).0)
                        == Some(LTX.to_string())
                    && workflow.meta.label == "LTX 2.3 I2V"
                    && saved_as_alice(&workflow.nodes)
            })
            .returning(|_, _, _| Ok(()));
        clients.diffusion = Arc::new(diffusion);
        let sent = exec(&repos, &clients, &alice(), vec![i2v_task(), i2v_task()]).await?;
        assert!(sent.command.is_none());
        assert_eq!(sent.prompt_ids.len(), 2);
        assert_ne!(sent.prompt_ids[0], sent.prompt_ids[1]);
        Ok(())
    }

    #[tokio::test]
    async fn an_i2v_pick_she_may_not_run_is_refused_and_nothing_is_sent() {
        for model in ["sdxl.safetensors", "anima.safetensors", "other.safetensors"] {
            let mut task = i2v_task();
            task.models = picked("video", model);
            // no submit expectations: sending panics
            let repos = repos(Some(user()), unused_queue());
            let result = exec(&repos, &Clients::with_workflows(), &alice(), vec![task]).await;
            assert!(matches!(result, Err(DomainError::NotAllowed(_))), "{model}");
        }
    }

    #[tokio::test]
    async fn an_image_that_is_not_ours_is_refused_before_anything_is_read() {
        let foreign = [
            Some("https://evil.example/photo.png".to_string()),
            Some(format!("{OWN}../../other-bucket/photo.png")),
            Some("https://s3.example/bucket/outputs-other/photo.png".to_string()),
            None,
        ];
        for image in foreign {
            let repos = repos(Some(user()), unused_queue());
            let mut clients = Clients::unused();
            clients
                .output
                .expect_public_url()
                .returning(|path| format!("{OWN}{}", path.0));
            let task = i2v_task_from(image.as_deref());
            let result = exec(&repos, &clients, &alice(), vec![task]).await;
            assert!(
                matches!(result, Err(DomainError::ValidationError(_))),
                "{image:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_i2v_task_must_name_a_workflow_before_anything_is_read() {
        let repos = repos(Some(user()), unused_queue());
        let mut clients = Clients::unused();
        clients
            .output
            .expect_public_url()
            .returning(|path| format!("{OWN}{}", path.0));
        let mut task = i2v_task();
        task.workflow = None;
        let result = exec(&repos, &clients, &alice(), vec![task]).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn a_batch_cannot_mix_i2v_with_text_to_image() {
        let repos = MockRepos {
            agent_command: unused_queue(),
            user: MockUserRepository::new(),
        };
        let tasks = vec![t2i_task("anima.safetensors"), i2v_task()];
        let result = exec(&repos, &Clients::unused(), &alice(), tasks).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn a_server_that_cannot_be_reached_is_an_error() {
        let repos = repos(Some(user()), unused_queue());
        let mut clients = Clients::with_workflows();
        let mut diffusion = MockDiffusionClient::new();
        diffusion
            .expect_submit()
            .returning(|_, _, _| Err(DomainError::HttpConnectionFailed("gpu is off".into())));
        clients.diffusion = Arc::new(diffusion);
        let result = exec(&repos, &clients, &alice(), vec![i2v_task()]).await;
        assert!(matches!(result, Err(DomainError::HttpConnectionFailed(_))));
    }
}

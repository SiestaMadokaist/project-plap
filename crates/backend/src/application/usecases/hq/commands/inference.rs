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
    comfy::workflow::api::PromptNodes,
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
use crate::application::usecases::hq::workflows::assert_workflow_of;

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

    /// The tasks, each with the checkpoint its user picked for that kind of inference. What
    /// the client put in `checkpoint` is ignored: the model to run is the user's to choose,
    /// not the request's. A user who picked none leaves it empty, so the workflow's own
    /// checkpoint is used.
    async fn tasks_with_user_checkpoint(&self) -> Result<Vec<Prepared>, DomainError> {
        let user = self.user().await?;
        let mut tasks = self.payload.tasks.clone();
        for task in &mut tasks {
            task.checkpoint = user.checkpoint_for(&task.args).unwrap_or_default().into();
        }
        Ok(tasks)
    }

    async fn queue(&self) -> Result<PushInferenceResponse, DomainError> {
        let tasks = self.tasks_with_user_checkpoint().await?;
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

    async fn read_workflow(&self, path: &StoragePath) -> Result<PromptNodes, DomainError> {
        let json = self
            .clients
            .model_storage()
            .read(path)
            .await
            .inspect_err(|_| tracing::error!("failed to read {path}"))?;
        Ok(serde_json::from_str(&json)?)
    }

    /// Every task is sent as it is read, so a failure in the middle leaves the earlier ones
    /// running: they can't be taken back.
    async fn send_i2v(&self) -> Result<PushInferenceResponse, DomainError> {
        let user = self.user().await?;
        let checkpoint = user
            .i2v_checkpoint
            .clone()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| DomainError::Prerequisite("the user has no i2v checkpoint".into()))?;
        // everything is checked before anything is read or sent
        let mut workflow_paths = Vec::new();
        for task in &self.payload.tasks {
            self.assert_own_image(task)?;
            workflow_paths.push(assert_workflow_of(
                WorkflowKind::I2v,
                task.wf_path.as_ref(),
            )?);
        }
        // each workflow is read once, however many tasks use it
        let mut templates: HashMap<StoragePath, PromptNodes> = HashMap::new();
        for path in &workflow_paths {
            if !templates.contains_key(path) {
                let template = self.read_workflow(path).await?;
                templates.insert(path.clone(), template);
            }
        }
        let diffusion = self.clients.diffusion();
        let signer = self.clients.attribution_signer();
        let mut prompt_ids = Vec::new();
        for (task, path) in self.payload.tasks.iter().zip(&workflow_paths) {
            let mut task = task.clone();
            task.checkpoint = checkpoint.clone();
            // The file ComfyUI saves is named after proof that this user asked for it, which
            // the worker that uploads it hands back, so the file ends up in their folder.
            let stem = signer.sign(&user.username, self.now).file_stem();
            let mut workflow = templates[path].clone();
            workflow.set_video_file_stem(&stem).map_err(|missing| {
                DomainError::ValidationError(format!("the i2v workflow has no {} node", missing.0))
            })?;
            let id = PromptId(uuid::Uuid::new_v4().to_string());
            diffusion.submit(&id, &task, &Some(workflow)).await?;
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
    use std::sync::Arc;

    use domain::{
        commands::command::{Action, ActionId},
        storyboard::inference::{I2V, T2I},
    };
    use pkg::{
        auth::claims::{AuthClaims, Username},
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
    use crate::application::ports::{
        clients::{
            diffusions::{DiffusionClient, MockDiffusionClient},
            storage::MockStorageClient,
        },
        repository::{
            agent_command::MockAgentCommandRepository, error::RepositoryError,
            user::MockUserRepository,
        },
    };
    use crate::infras::attribution::HmacAttribution;

    const LTX_SAMPLE: &str = include_str!(
        "../../../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-ltx.json"
    );

    /// What the storage holds for the LTX workflow: for now the bare nodes, which is what
    /// `read_workflow` reads. The sample wraps them in `{ "meta", "nodes" }`.
    fn ltx_template() -> String {
        let file: serde_json::Value = serde_json::from_str(LTX_SAMPLE).unwrap();
        file["nodes"].to_string()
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

    fn user(t2i_checkpoint: Option<&str>, i2v_checkpoint: Option<&str>) -> User {
        User {
            username: Username("alice".into()),
            activated_at: Some(Timestamp(1)),
            address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
            created_at: Timestamp(1),
            last_login: None,
            t2i_checkpoint: t2i_checkpoint.map(Into::into),
            i2v_checkpoint: i2v_checkpoint.map(Into::into),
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

    /// repos that panic if the queue or the users are used
    fn unused_repos() -> MockRepos {
        MockRepos {
            agent_command: MockAgentCommandRepository::new(),
            user: MockUserRepository::new(),
        }
    }

    fn prepared(args: InferenceArgs) -> Prepared {
        Prepared {
            wf_path: None,
            // what a client may send: it is not used
            checkpoint: "client-picked.safetensors".into(),
            evaluated: Evaluated::new(Compiled("a scene".into())),
            args,
        }
    }

    fn task() -> Prepared {
        prepared(InferenceArgs::Anima(T2I {
            height: Px(512),
            width: Px(512),
            n: Counter(1),
            step: Counter(1),
            image_ref: None,
        }))
    }

    /// the workflow the i2v tasks pick, from `/workflows/list`
    const LTX: &str = "workflows/i2v/ltx.json";

    fn i2v_task_from(image: Option<&str>) -> Prepared {
        let mut task = prepared(InferenceArgs::LTX(I2V {
            duration: Second(10),
            fps: Counter(20),
            image_ref: image.map(|url| URL(url.into())),
        }));
        task.wf_path = Some(StoragePath(LTX.into()));
        task
    }

    fn i2v_task() -> Prepared {
        i2v_task_from(Some(&format!("{OWN}alice/2026-12-06/video/photo.png")))
    }

    fn payload(tasks: Vec<Prepared>) -> PushInferencePayload {
        PushInferencePayload {
            action_id: ActionId("action".into()),
            tasks,
            priority: 1,
        }
    }

    async fn exec(
        repos: &MockRepos,
        clients: &Clients,
        ctx: &Context,
        tasks: Vec<Prepared>,
    ) -> Result<PushInferenceResponse, DomainError> {
        PushInferenceSvc::new(repos, clients, ctx, payload(tasks), Timestamp(100))
            .exec()
            .await
    }

    /// a queue that takes one command, whose tasks all have `checkpoint`
    fn queue_expecting(checkpoint: &'static str, tasks: usize) -> MockAgentCommandRepository {
        let mut agent_command = MockAgentCommandRepository::new();
        agent_command
            .expect_insert_new()
            .times(1)
            .withf(move |command| match &command.action {
                Action::InferenceT2I(args) => {
                    args.tasks.len() == tasks
                        && args.tasks.iter().all(|t| t.checkpoint == checkpoint)
                }
                _ => false,
            })
            .returning(|command| Ok(command.action_id));
        agent_command
    }

    // --- text to image: the queue

    #[tokio::test]
    async fn queues_one_step_per_task_with_the_users_checkpoint() -> Result<(), DomainError> {
        let queue = queue_expecting("mine.safetensors", 2);
        let repos = repos(Some(user(Some("mine.safetensors"), None)), queue);
        let sent = exec(&repos, &Clients::unused(), &alice(), vec![task(), task()]).await?;
        let command = sent.command.expect("queued");
        assert!(sent.prompt_ids.is_empty());
        let value = serde_json::to_value(&command)?;
        assert_eq!(value["progress"]["total"], serde_json::json!(Index0(2)));
        assert_eq!(value["progress"]["progress"], serde_json::json!(Index0(0)));
        assert_eq!(command.created_at, Timestamp(100));
        Ok(())
    }

    #[tokio::test]
    async fn a_user_without_a_checkpoint_leaves_the_workflows_own() -> Result<(), DomainError> {
        for none in [None, Some("")] {
            let repos = repos(Some(user(none, None)), queue_expecting("", 1));
            exec(&repos, &Clients::unused(), &alice(), vec![task()]).await?;
        }
        Ok(())
    }

    #[tokio::test]
    async fn rejects_empty_tasks() {
        let mut queue = MockAgentCommandRepository::new();
        queue.expect_insert_new().never();
        let repos = repos(Some(user(None, None)), queue);
        let result = exec(&repos, &Clients::unused(), &alice(), vec![]).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn a_guest_cannot_queue() {
        let guest = Context::guest(trace_id());
        let result = exec(&unused_repos(), &Clients::unused(), &guest, vec![task()]).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn an_unknown_user_cannot_queue() {
        let mut queue = MockAgentCommandRepository::new();
        queue.expect_insert_new().never();
        let repos = repos(None, queue);
        let result = exec(&repos, &Clients::unused(), &alice(), vec![task()]).await;
        assert!(matches!(result, Err(DomainError::NotFound)));
    }

    #[tokio::test]
    async fn taken_action_id_is_a_conflict() {
        let mut queue = MockAgentCommandRepository::new();
        queue
            .expect_insert_new()
            .returning(|_| Err(RepositoryError::Conflict("taken".into())));
        let repos = repos(Some(user(None, None)), queue);
        let result = exec(&repos, &Clients::unused(), &alice(), vec![task()]).await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }

    // --- i2v: sent directly

    /// clients for a request that gets as far as the i2v server
    fn i2v_clients(submits: usize) -> Clients {
        let mut model = MockStorageClient::new();
        model
            .expect_read()
            .withf(|path| path.0 == LTX)
            .once()
            .returning(|_| Ok(ltx_template()));
        let mut output = MockStorageClient::new();
        output
            .expect_public_url()
            .returning(|path| format!("https://s3.example/bucket/outputs/{}", path.0));
        let mut diffusion = MockDiffusionClient::new();
        diffusion
            .expect_submit()
            .times(submits)
            .withf(|id, task, workflow| {
                uuid::Uuid::parse_str(&id.0).is_ok()
                    && task.checkpoint == "video.safetensors"
                    && task.wf_path.as_ref().map(|p| p.0.as_str()) == Some(LTX)
                    && workflow
                        .as_ref()
                        .is_some_and(|w| w.len() == 54 && saved_as_alice(w))
            })
            .returning(|_, _, _| Ok(()));
        Clients {
            diffusion: Arc::new(diffusion),
            model,
            output,
            signer: signer(),
        }
    }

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
        let mut queue = MockAgentCommandRepository::new();
        queue.expect_insert_new().never();
        let repos = repos(Some(user(None, Some("video.safetensors"))), queue);
        let clients = i2v_clients(2);
        let sent = exec(&repos, &clients, &alice(), vec![i2v_task(), i2v_task()]).await?;
        assert!(sent.command.is_none());
        assert_eq!(sent.prompt_ids.len(), 2);
        assert_ne!(sent.prompt_ids[0], sent.prompt_ids[1]);
        Ok(())
    }

    #[tokio::test]
    async fn a_user_without_an_i2v_checkpoint_gets_an_error_and_nothing_is_sent() {
        for none in [None, Some("")] {
            let repos = repos(Some(user(Some("image.safetensors"), none)), unused_queue());
            // no storage or server expectations: they panic if used
            let result = exec(&repos, &Clients::unused(), &alice(), vec![i2v_task()]).await;
            assert!(
                matches!(result, Err(DomainError::Prerequisite(_))),
                "{none:?}"
            );
        }
    }

    fn unused_queue() -> MockAgentCommandRepository {
        let mut queue = MockAgentCommandRepository::new();
        queue.expect_insert_new().never();
        queue
    }

    #[tokio::test]
    async fn an_image_that_is_not_ours_is_refused_before_anything_is_sent() {
        let foreign = [
            Some("https://evil.example/photo.png"),
            // looks like ours, but walks out of it
            Some(&format!("{OWN}../../other-bucket/photo.png") as &str),
            // not ours by prefix
            Some("https://s3.example/bucket/outputs-other/photo.png"),
            None,
        ];
        for image in foreign {
            let repos = repos(Some(user(None, Some("video.safetensors"))), unused_queue());
            let mut clients = Clients::unused();
            clients
                .output
                .expect_public_url()
                .returning(|path| format!("https://s3.example/bucket/outputs/{}", path.0));
            let result = exec(&repos, &clients, &alice(), vec![i2v_task_from(image)]).await;
            assert!(
                matches!(result, Err(DomainError::ValidationError(_))),
                "{image:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_workflow_outside_the_i2v_folder_is_refused_before_anything_is_read() {
        let picks = [
            None,
            Some("workflows/t2i/anima.json"),
            Some("workflows/i2v/../t2i/anima.json"),
            Some("workflows/i2v-LTX_2.3"),
            Some("users/secrets.json"),
        ];
        for pick in picks {
            let repos = repos(Some(user(None, Some("video.safetensors"))), unused_queue());
            let mut clients = Clients::unused();
            clients
                .output
                .expect_public_url()
                .returning(|path| format!("https://s3.example/bucket/outputs/{}", path.0));
            let mut task = i2v_task();
            task.wf_path = pick.map(|p| StoragePath(p.into()));
            // no read or submit expectations: they panic if used
            let result = exec(&repos, &clients, &alice(), vec![task]).await;
            assert!(
                matches!(result, Err(DomainError::ValidationError(_))),
                "{pick:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_batch_cannot_mix_i2v_with_text_to_image() {
        // nothing is looked up, queued or sent
        let result = exec(
            &unused_repos(),
            &Clients::unused(),
            &alice(),
            vec![task(), i2v_task()],
        )
        .await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn a_server_that_cannot_be_reached_is_an_error() {
        let repos = repos(Some(user(None, Some("video.safetensors"))), unused_queue());
        let mut clients = i2v_clients(0);
        let mut diffusion = MockDiffusionClient::new();
        diffusion
            .expect_submit()
            .returning(|_, _, _| Err(DomainError::HttpConnectionFailed("gpu is off".into())));
        clients.diffusion = Arc::new(diffusion);
        let result = exec(&repos, &clients, &alice(), vec![i2v_task()]).await;
        assert!(matches!(result, Err(DomainError::HttpConnectionFailed(_))));
    }
}

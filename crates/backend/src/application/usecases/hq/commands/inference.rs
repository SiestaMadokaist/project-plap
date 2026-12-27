//! What queueing a batch and calling it have in common: the user, and the checks every task passes
//! before anything is queued or sent.

use domain::{
    ctx::Context,
    errors::DomainError,
    storage::StoragePath,
    storyboard::{inference::InferenceArgs, prepared::Prepared},
    user::User,
};
use pkg::{
    auth::attribution::stem_for_draft,
    comfy::workflow::template::WorkflowFile,
    macros::trait_clients,
    types::{strings::URL, time::Timestamp},
};

use crate::application::{
    ports::{
        clients::{
            attribution::AttributionSigner,
            container::{HasAttributionSigner, HasModelStorage, HasOutputStorage},
            storage::StorageClient,
        },
        repository::{
            container::{HasSavedModel, HasUser},
            saved_model::SavedModelRepository,
            user::UserRepository,
        },
    },
    usecases::hq::workflows::{
        assert_loras, assert_models, cache::HasWorkflowCache, workflow_path,
    },
};

trait_clients!(
    InferenceChecks,
    HasModelStorage,
    HasOutputStorage,
    HasAttributionSigner,
    HasWorkflowCache
);

/// the logged-in user, with what they saved among their models
pub async fn load_user<R: HasUser + HasSavedModel>(
    repos: &R,
    ctx: &Context,
) -> Result<User, DomainError> {
    let auth = ctx
        .auth()
        .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
    let mut user = repos.user().get(&auth.username).await?;
    user.add_saved(&repos.saved_model().list(&auth.username).await?);
    Ok(user)
}

/// a task that passed the checks, with the workflow it runs
pub struct Checked {
    pub task: Prepared,
    pub workflow: WorkflowFile,
}

/// Each image of an i2v task is fetched by the server that runs it, so it has to be one of ours:
/// anything else would have a machine of ours fetch whatever address it was given.
fn assert_own_image<C: InferenceChecks>(clients: &C, task: &Prepared) -> Result<(), DomainError> {
    let InferenceArgs::LTX(args) = &task.args else {
        return Ok(());
    };
    let image = args
        .image_ref
        .as_ref()
        .ok_or_else(|| DomainError::ValidationError("i2v needs an image_ref".into()))?;
    let own = clients
        .output_storage()
        .public_url(&StoragePath(String::new()));
    // `..` could walk out of our folder
    let ours = |url: &URL| url.0.starts_with(&own) && !url.0.contains("..");
    if !ours(image) || !args.last_image_ref.as_ref().is_none_or(ours) {
        return Err(DomainError::ValidationError(
            "image_ref and last_image_ref must be files of the output storage".into(),
        ));
    }
    Ok(())
}

/// Checks every task, each against the kind of its own arguments: its images are ours, it names a
/// workflow of its kind, and it picks, for every model slot of that workflow, one of the user's
/// models that fits it. Nothing is queued or sent before all of them pass.
///
/// Each task also gets the proof that `user` asked for it, in `output_stem`: whatever a request put
/// there is replaced. The stem also says which draft the task was made from, if it says.
pub async fn check_tasks<C: InferenceChecks>(
    clients: &C,
    user: &User,
    tasks: &[Prepared],
    now: Timestamp,
) -> Result<Vec<Checked>, DomainError> {
    if tasks.is_empty() {
        return Err(DomainError::ValidationError(
            "tasks must not be empty".into(),
        ));
    }
    let mut paths = Vec::new();
    for task in tasks {
        assert_own_image(clients, task)?;
        if let InferenceArgs::LTX(args) = &task.args {
            args.checked_megapixels()?;
        }
        paths.push(workflow_path(
            task.args.workflow_kind(),
            task.workflow.as_ref(),
        )?);
    }
    // all are read before any task is checked against its own
    let mut workflows = Vec::new();
    for path in &paths {
        let cache = clients.workflow_cache();
        workflows.push(cache.load(clients.model_storage(), path).await?);
    }
    let signer = clients.attribution_signer();
    let mut checked = Vec::new();
    for (task, workflow) in tasks.iter().zip(workflows) {
        assert_models(user, &workflow.meta, &task.models)?;
        match &task.args {
            InferenceArgs::Anima(args) => assert_loras(user, &workflow.meta, &args.loras)?,
            InferenceArgs::LTX(args) => workflow
                .meta
                .check_last_frame(args.last_image_ref.is_some())
                .map_err(|e| DomainError::ValidationError(e.to_string()))?,
        }
        let mut task = task.clone();
        let stem = signer.sign(&user.username, now).file_stem();
        task.output_stem = Some(match &task.draft_id {
            Some(draft) => stem_for_draft(&stem, draft.as_str()),
            None => stem,
        });
        checked.push(Checked { task, workflow });
    }
    Ok(checked)
}

/// What the usecases' tests share: clients that hold the sample workflows, and a user who may run
/// the sample models.
#[cfg(test)]
pub mod fixtures {
    use std::{collections::BTreeMap, sync::Arc};

    use domain::{
        storyboard::{
            inference::{I2V, T2I},
            workflow::{WorkflowKind, WorkflowName},
        },
        user::{AllowedModel, Role},
    };
    use pkg::{
        auth::claims::{AuthClaims, Username},
        comfy::workflow::template::Loader,
        id::{TraceFlag, TraceId},
        prompt::{base::Compiled, evaluated::Evaluated},
        types::{
            crypto::Eth0x,
            time::Second,
            unit::{Counter, Px},
        },
    };

    use super::*;
    use crate::{
        application::ports::clients::{
            container::HasDiffusion, diffusions::DiffusionClient, diffusions::MockDiffusionClient,
            storage::MockStorageClient,
        },
        application::usecases::hq::workflows::cache::WorkflowCache,
        infras::attribution::HmacAttribution,
    };

    pub const T2I_SAMPLE: &str = include_str!(
        "../../../../../../../samples/inputs/jsons/infras/comfyui/workflows/t2i-anima.json"
    );
    pub const LTX_SAMPLE: &str = include_str!(
        "../../../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-ltx.json"
    );
    pub const FLF_SAMPLE: &str = include_str!(
        "../../../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-minimax-flf.json"
    );
    /// where the tasks find them
    pub const T2I_PATH: &str = "workflows/t2i/portrait.json";
    pub const LTX_PATH: &str = "workflows/i2v/ltx.json";
    pub const FLF_PATH: &str = "workflows/i2v/flf.json";
    pub const OWN: &str = "https://s3.example/bucket/outputs/";

    pub fn signer() -> HmacAttribution {
        HmacAttribution::new("a-secret-of-some-length").unwrap()
    }

    pub struct Clients {
        pub diffusion: Arc<MockDiffusionClient>,
        pub model: MockStorageClient,
        pub output: MockStorageClient,
        pub signer: HmacAttribution,
        pub workflows: WorkflowCache,
    }

    impl Clients {
        /// The model storage holds the sample workflows; nothing is sent anywhere.
        pub fn with_workflows() -> Self {
            let mut model = MockStorageClient::new();
            model.expect_read().returning(|path| match path.0.as_str() {
                T2I_PATH => Ok(T2I_SAMPLE.into()),
                LTX_PATH => Ok(LTX_SAMPLE.into()),
                FLF_PATH => Ok(FLF_SAMPLE.into()),
                _ => Err(DomainError::NotFound),
            });
            let mut clients = Self::unused();
            clients.model = model;
            clients.own_images();
            clients
        }

        /// clients that panic if they are used
        pub fn unused() -> Self {
            Self {
                diffusion: Arc::new(MockDiffusionClient::new()),
                model: MockStorageClient::new(),
                output: MockStorageClient::new(),
                signer: signer(),
                workflows: WorkflowCache::default(),
            }
        }

        /// the output storage answers where its files are, which is what an image has to be under
        pub fn own_images(&mut self) {
            self.output
                .expect_public_url()
                .returning(|path| format!("{OWN}{}", path.0));
        }
    }

    impl HasDiffusion for Clients {
        fn diffusion(&self, _: WorkflowKind) -> Box<dyn DiffusionClient> {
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

    impl HasWorkflowCache for Clients {
        fn workflow_cache(&self) -> &WorkflowCache {
            &self.workflows
        }
    }

    impl HasAttributionSigner for Clients {
        type Signer = HmacAttribution;
        fn attribution_signer(&self) -> &Self::Signer {
            &self.signer
        }
    }

    pub fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    pub fn alice() -> Context {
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
            saved: false,
        }
    }

    /// alice may run an anima and a minimax diffusion model, an LTX and an SDXL checkpoint
    pub fn user() -> User {
        User {
            username: Username("alice".into()),
            activated_at: Some(Timestamp(1)),
            address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
            created_at: Timestamp(1),
            last_login: None,
            role: Role::Creator,
            models: vec![
                allowed("anima.safetensors", Loader::Unet, "anima"),
                allowed("ltx.safetensors", Loader::Checkpoint, "ltx"),
                allowed("minimax.safetensors", Loader::Unet, "minimax"),
                allowed("sdxl.safetensors", Loader::Checkpoint, "sdxl"),
                allowed("style.safetensors", Loader::Lora, "anima"),
                allowed("motion.safetensors", Loader::Lora, "ltx"),
            ],
            attribution_ttl: None,
            is_owner: false,
        }
    }

    pub fn workflow(name: &str) -> WorkflowName {
        WorkflowName(name.into())
    }

    pub fn picked(slot: &str, file: &str) -> BTreeMap<String, String> {
        BTreeMap::from([(slot.to_string(), file.to_string())])
    }

    pub fn t2i_task(model: &str) -> Prepared {
        Prepared {
            workflow: Some(workflow("portrait")),
            output_stem: None,
            models: picked("image", model),
            evaluated: Evaluated::new(Compiled("a scene".into())),
            keyword: Default::default(),
            draft_id: None,
            args: InferenceArgs::Anima(T2I {
                height: Px(512),
                width: Px(512),
                n: Counter(1),
                step: Counter(1),
                loras: Vec::new(),
            }),
        }
    }

    pub fn i2v_task_from(image: Option<&str>) -> Prepared {
        Prepared {
            workflow: Some(workflow("ltx")),
            output_stem: None,
            models: picked("video", "ltx.safetensors"),
            evaluated: Evaluated::new(Compiled("a scene".into())),
            keyword: Default::default(),
            draft_id: None,
            args: InferenceArgs::LTX(I2V {
                duration: Second(10),
                fps: Counter(20),
                image_ref: image.map(|url| URL(url.into())),
                last_image_ref: None,
                megapixels: None,
            }),
        }
    }

    pub fn i2v_task() -> Prepared {
        i2v_task_from(Some(&format!("{OWN}alice/2026-12-06/video/photo.png")))
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::draft::DraftID;
    use pkg::auth::attribution::Attribution;

    use super::{fixtures::*, *};
    use crate::application::ports::clients::attribution::AttributionSigner;

    async fn check(clients: &Clients, tasks: Vec<Prepared>) -> Result<Vec<Checked>, DomainError> {
        check_tasks(clients, &user(), &tasks, Timestamp(100)).await
    }

    #[tokio::test]
    async fn a_task_of_each_kind_runs_its_own_workflow() -> Result<(), DomainError> {
        let clients = Clients::with_workflows();
        let checked = check(&clients, vec![t2i_task("anima.safetensors"), i2v_task()]).await?;
        assert_eq!(checked[0].workflow.meta.label, "Anima T2I");
        assert_eq!(checked[1].workflow.meta.label, "LTX 2.3 I2V");
        Ok(())
    }

    #[tokio::test]
    async fn every_output_is_named_after_the_proof_and_a_request_cannot_set_it(
    ) -> Result<(), DomainError> {
        let clients = Clients::with_workflows();
        let mut forged_video = i2v_task();
        forged_video.output_stem = Some("bob-1-".to_string() + &"ab".repeat(32));
        let mut forged_image = t2i_task("anima.safetensors");
        forged_image.output_stem = Some("anything".into());
        let checked = check(&clients, vec![forged_video, forged_image]).await?;
        let stem = checked[0]
            .task
            .output_stem
            .clone()
            .expect("a video has one");
        let proof = Attribution::from_file_name(&format!("{stem}_00001_.mp4")).expect("a proof");
        assert_eq!(proof.username.0, "alice");
        assert_eq!(proof.issued_at, Timestamp(100));
        assert!(signer().verify(&proof));
        let image = checked[1]
            .task
            .output_stem
            .clone()
            .expect("an image has one");
        assert!(image.starts_with("alice-100-"), "{image}");
        Ok(())
    }

    #[tokio::test]
    async fn the_stem_says_which_draft_it_is_for() -> Result<(), DomainError> {
        let clients = Clients::with_workflows();
        let mut task = i2v_task();
        task.draft_id = Some(DraftID::try_from("alice-5".to_string()).expect("an id"));
        let checked = check(&clients, vec![task]).await?;
        let stem = checked[0].task.output_stem.clone().expect("named");
        let name = format!("{stem}_00001_.mp4");
        assert_eq!(DraftID::from_file_name(&name), checked[0].task.draft_id);
        Ok(())
    }

    #[tokio::test]
    async fn the_first_task_to_fail_stops_the_rest() {
        let refused = |result: Result<Vec<Checked>, DomainError>| {
            matches!(
                result,
                Err(DomainError::ValidationError(_) | DomainError::NotAllowed(_))
            )
        };
        let clients = Clients::with_workflows();
        // a model she may not run, in the second task
        let mut other_model = t2i_task("anima.safetensors");
        other_model.models = picked("image", "sdxl.safetensors");
        assert!(refused(
            check(&clients, vec![t2i_task("anima.safetensors"), other_model]).await
        ));
        // no workflow; an image that isn't ours; no tasks at all
        let mut unnamed = t2i_task("anima.safetensors");
        unnamed.workflow = None;
        assert!(refused(check(&clients, vec![unnamed]).await));
        for image in [
            Some("https://evil.example/photo.png".to_string()),
            Some(format!("{OWN}../../other-bucket/photo.png")),
            Some("https://s3.example/bucket/outputs-other/photo.png".to_string()),
            None,
        ] {
            let result = check(&clients, vec![i2v_task_from(image.as_deref())]).await;
            assert!(refused(result), "{image:?}");
        }
        assert!(refused(check(&clients, vec![]).await));
    }

    #[tokio::test]
    async fn a_last_image_is_optional_ours_and_only_where_it_can_end() {
        let clients = Clients::with_workflows();
        let task = |name: &str, model: &str, last: Option<String>| {
            let mut task = i2v_task();
            task.workflow = Some(workflow(name));
            task.models = picked("video", model);
            if let InferenceArgs::LTX(args) = &mut task.args {
                args.last_image_ref = last.map(URL);
            }
            vec![task]
        };
        let flf = |last| task("flf", "minimax.safetensors", last);
        let own = Some(format!("{OWN}alice/end.png"));
        assert!(check(&clients, flf(own.clone())).await.is_ok());
        assert!(check(&clients, flf(None)).await.is_ok());
        assert!(
            check(&clients, flf(Some("https://evil.example/end.png".into())))
                .await
                .is_err()
        );
        assert!(check(&clients, task("ltx", "ltx.safetensors", own))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_lora_has_to_be_one_of_the_users_of_the_workflows_family() {
        let clients = Clients::with_workflows();
        let with = |loras: &[&str]| {
            let mut task = t2i_task("anima.safetensors");
            if let InferenceArgs::Anima(args) = &mut task.args {
                args.loras = loras.iter().map(|x| x.to_string()).collect();
            }
            vec![task]
        };
        assert!(check(&clients, with(&["style.safetensors"])).await.is_ok());
        // unknown, of another family, not a LoRA, and the same one twice
        for loras in [
            &["other.safetensors"][..],
            &["motion.safetensors"],
            &["anima.safetensors"],
            &["style.safetensors", "style.safetensors"],
        ] {
            assert!(check(&clients, with(loras)).await.is_err(), "{loras:?}");
        }
    }

    #[tokio::test]
    async fn a_workflow_is_read_once_however_many_requests_use_it() -> Result<(), DomainError> {
        let mut clients = Clients::unused();
        clients
            .model
            .expect_read()
            .once()
            .returning(|_| Ok(T2I_SAMPLE.into()));
        let task = t2i_task("anima.safetensors");
        check(&clients, vec![task.clone(), task.clone()]).await?;
        check(&clients, vec![task]).await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_workflow_that_failed_to_load_is_read_again() {
        let mut clients = Clients::unused();
        clients
            .model
            .expect_read()
            .times(2)
            .returning(|_| Err(DomainError::NotFound));
        for _ in 0..2 {
            let result = check(&clients, vec![t2i_task("anima.safetensors")]).await;
            assert!(matches!(result, Err(DomainError::NotFound)));
        }
    }

    #[tokio::test]
    async fn a_workflow_is_read_from_the_folder_of_the_tasks_kind() {
        // `ltx` is a video workflow: a text to image task naming it looks in workflows/t2i/
        let clients = Clients::with_workflows();
        let mut task = t2i_task("anima.safetensors");
        task.workflow = Some(workflow("ltx"));
        let result = check(&clients, vec![task]).await;
        assert!(
            matches!(result, Err(DomainError::NotFound)),
            "{:?}",
            result.err()
        );
    }

    #[tokio::test]
    async fn a_workflow_without_its_meta_is_refused() {
        let mut clients = Clients::unused();
        let bare =
            serde_json::from_str::<serde_json::Value>(T2I_SAMPLE).unwrap()["nodes"].to_string();
        clients
            .model
            .expect_read()
            .returning(move |_| Ok(bare.clone()));
        let result = check(&clients, vec![t2i_task("anima.safetensors")]).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }
}

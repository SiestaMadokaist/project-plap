use std::{collections::VecDeque, sync::Arc};

use domain::{
    commands::command::ActionId,
    storyboard::{
        inference::{InferenceArgs, T2I},
        prepared::Prepared,
        workflow::WorkflowKind,
    },
};
use pkg::{
    prompt::{base::Compiled, evaluated::Evaluated},
    types::{
        time::Timestamp,
        unit::{Counter, Px},
    },
};

use super::*;
use crate::application::ports::{
    clients::{
        container::{HasCivitai, HasDiffusion, HasModelStorage, HasNotification},
        diffusions::{DiffusionClient, MockDiffusionClient, PromptStatus},
        inference_model_provider::InferenceModelProvider,
        notification::MockNotificationClient,
        storage::MockStorageClient,
    },
    repository::{agent_command::MockAgentCommandRepository, container::HasAgentCommand},
};

struct Repos(MockAgentCommandRepository);

impl HasAgentCommand for Repos {
    type AgentCommand = MockAgentCommandRepository;
    fn agent_command(&self) -> &Self::AgentCommand {
        &self.0
    }
}

struct Clients {
    diffusion: Arc<MockDiffusionClient>,
    storage: MockStorageClient,
}

impl HasDiffusion for Clients {
    fn diffusion(&self, kind: WorkflowKind) -> Box<dyn DiffusionClient> {
        assert_eq!(kind, WorkflowKind::T2i, "a t2i task goes to the t2i server");
        Box::new(self.diffusion.clone())
    }
}
impl HasModelStorage for Clients {
    type ModelStorage = MockStorageClient;
    fn model_storage(&self) -> &Self::ModelStorage {
        &self.storage
    }
}
impl HasNotification for Clients {
    type Notification = MockNotificationClient;
    fn notification(&self) -> MockNotificationClient {
        unimplemented!("inference never announces a download")
    }
}
impl HasCivitai for Clients {
    fn civitai(&self) -> Box<dyn InferenceModelProvider> {
        unimplemented!("inference never downloads models")
    }
}

/// a server answering each `status` call with the next entry of `statuses`
fn diffusion(statuses: Vec<PromptStatus>, submits: usize) -> MockDiffusionClient {
    let mut client = MockDiffusionClient::new();
    let calls = statuses.len();
    let mut statuses = VecDeque::from(statuses);
    client
        .expect_status()
        .times(calls)
        .returning(move |_| Ok(statuses.pop_front().expect("counted by times")));
    client
        .expect_submit()
        .times(submits)
        .returning(|_, _, _| Ok(()));
    client
}

/// the workflow every task names, as the model storage holds it
const T2I: &str = "workflows/t2i/portrait.json";
const T2I_SAMPLE: &str = include_str!(
    "../../../../../../../samples/inputs/jsons/infras/comfyui/workflows/t2i-anima.json"
);

fn clients(diffusion: MockDiffusionClient) -> Clients {
    let mut storage = MockStorageClient::new();
    storage
        .expect_read()
        .withf(|path| path.0 == T2I)
        .returning(|_| Ok(T2I_SAMPLE.into()));
    Clients {
        diffusion: Arc::new(diffusion),
        storage,
    }
}

fn command(tasks: usize) -> CommandDomain {
    let task = Prepared {
        output_stem: None,
        workflow: Some(domain::storyboard::workflow::WorkflowName(
            "portrait".into(),
        )),
        models: [("image".to_string(), "anima.safetensors".to_string())].into(),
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
    };
    CommandDomain::inference(
        ActionId("action".into()),
        vec![task; tasks],
        1,
        Timestamp(100),
    )
    .expect("has tasks")
}

/// a repository expecting one `set_progress` matching `check`
fn repos(stage: CommandStage, check: impl Fn(&Progression) -> bool + Send + 'static) -> Repos {
    let mut repo = MockAgentCommandRepository::new();
    repo.expect_set_progress()
        .withf(move |_, progress| check(progress))
        .times(1)
        .returning(move |_, progress| {
            let mut updated = command(2);
            updated.progress = progress.clone();
            updated.stage = stage;
            Ok(updated)
        });
    Repos(repo)
}

async fn exec(repos: &Repos, clients: &Clients) -> Result<CommandStage, DomainError> {
    CommandHandler::new(repos, clients, command(2)).exec().await
}

#[tokio::test(start_paused = true)]
async fn runs_a_single_task_of_the_batch() -> Result<(), DomainError> {
    use PromptStatus::*;
    let repos = repos(CommandStage::InProgress, |p| {
        p.next_index() == 1 && !p.is_done()
    });
    let clients = clients(diffusion(vec![Unknown, Queued, Queued, Succeeded], 1));
    exec(&repos, &clients).await?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn does_not_submit_a_known_prompt_again() -> Result<(), DomainError> {
    use PromptStatus::*;
    let repos = repos(CommandStage::InProgress, |p| p.next_index() == 1);
    exec(&repos, &clients(diffusion(vec![Succeeded], 0))).await?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn failed_task_fails_the_command() -> Result<(), DomainError> {
    let repos = repos(CommandStage::Failed, |p| {
        let reason = serde_json::to_string(p).expect("serializable");
        p.is_failed() && p.next_index() == 0 && reason.contains("out of memory")
    });
    let failed = PromptStatus::Failed("out of memory".into());
    exec(&repos, &clients(diffusion(vec![failed], 0))).await?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_prompt_that_keeps_disappearing() -> Result<(), DomainError> {
    let repos = repos(CommandStage::Failed, Progression::is_failed);
    let statuses = vec![PromptStatus::Unknown; 4];
    exec(&repos, &clients(diffusion(statuses, 3))).await?;
    Ok(())
}

#[tokio::test]
async fn unreachable_server_leaves_the_command_queued() {
    let mut repo = MockAgentCommandRepository::new();
    repo.expect_set_progress().never();
    let mut client = MockDiffusionClient::new();
    client
        .expect_status()
        .returning(|_| Err(DomainError::HttpConnectionFailed("refused".into())));
    let result = exec(&Repos(repo), &clients(client)).await;
    assert!(matches!(result, Err(DomainError::HttpConnectionFailed(_))));
}

#[tokio::test]
async fn deleted_command_counts_as_cancelled() -> Result<(), DomainError> {
    let mut repo = MockAgentCommandRepository::new();
    repo.expect_set_progress()
        .returning(|id, _| Err(RepositoryError::NotFound(id.clone())));
    let clients = clients(diffusion(vec![PromptStatus::Succeeded], 0));
    let stage = exec(&Repos(repo), &clients).await?;
    assert!(matches!(stage, CommandStage::Cancelled));
    Ok(())
}

use domain::{
    commands::{
        command::{Action, CommandStage},
        job::{pick_job, InferenceJob, Job},
        network::ModelSrc,
        transfer::{box_filename, TransferJob},
    },
    ctx::Context,
    errors::DomainError,
};
use dto::resources::work::NextWorkResponse;
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::{Timestamp, TimestampMS},
};

use crate::application::ports::{
    clients::{container::HasModelResolver, model_resolver::ModelResolver},
    repository::{
        agent_command::AgentCommandRepository,
        container::{HasAgentCommand, HasWorker},
        error::RepositoryError,
        worker::WorkerRepository,
    },
    usecase::UsecaseAPI,
};
use crate::application::usecases::agent::command_handler::prompt_id;

/// how many commands in progress are looked through
const QUEUE_DEPTH: i32 = 100;

trait_repos!(NextWorkRepos, HasWorker, HasAgentCommand);
trait_clients!(NextWorkClients, HasModelResolver);

/// `POST /hq/work/next`, a worker route: only `ctx.worker()`.
///
/// It looks through the commands in progress for `pick_job`'s and re-reads it (the index behind
/// `by_stage` lags, so one already finished can still be listed). A download is resolved **now**,
/// so its url is fresh however long the command waited. A batch gives one task, its next, so a
/// priority change or deletion applies before the one after it.
///
/// Nothing is written to the command: it stays in progress until `finish`, and is handed out again
/// to anyone who asks. That is what makes a box dying mid-download harmless.
///
/// A version civitai does not have (`NotFound`) fails that command and looks further, so it can't
/// block the queue. Any other error is returned, and the worker asks again later.
///
/// `touch_activity` (best effort) **only when there is a job**: the poll alone must not keep an
/// idle box alive. A worker asks again while downloading for the same reason, or a long download
/// looks idle and the box is reaped.
///
/// PARKED(single-worker): no lease. And `worker-trusted` reads the same queue directly: while it
/// runs it takes these downloads first.
pub struct NextWorkSvc<'a, R: NextWorkRepos, C: NextWorkClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    now: TimestampMS,
}

impl<'a, R: NextWorkRepos, C: NextWorkClients> NextWorkSvc<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, ctx: &'a Context, now: TimestampMS) -> Self {
        Self {
            repos,
            clients,
            ctx,
            now,
        }
    }
}

impl<R: NextWorkRepos, C: NextWorkClients> UsecaseAPI<NextWorkResponse> for NextWorkSvc<'_, R, C> {
    async fn exec(&self) -> Result<NextWorkResponse, DomainError> {
        let worker = self.ctx.worker().ok_or(DomainError::NotAllowed(
            "only a worker can ask for work".into(),
        ))?;
        let commands = self.repos.agent_command();
        let mut listed = commands
            .by_stage(CommandStage::InProgress, QUEUE_DEPTH)
            .await?;
        while let Some(candidate) = pick_job(&listed) {
            let id = candidate.action_id.clone();
            listed.retain(|command| command.action_id != id);
            let mut command = match commands.get(&id).await {
                Ok(command) => command,
                Err(RepositoryError::NotFound(_)) => continue,
                Err(e) => return Err(e.into()),
            };
            if pick_job(std::slice::from_ref(&command)).is_none() {
                continue;
            }
            let job = match &command.action {
                Action::InferenceT2I(batch) => {
                    let step = command.progress.next_index();
                    batch.tasks.get(step).map(|task| {
                        Job::Inference(Box::new(InferenceJob {
                            action_id: id.clone(),
                            step,
                            prompt_id: prompt_id(&command, step).0,
                            task: task.clone(),
                        }))
                    })
                }
                Action::Network(args) => {
                    let ModelSrc::Civitai(version) = &args.src else {
                        continue;
                    };
                    match self.clients.model_resolver().resolve(version).await {
                        Ok(model) => Some(Job::Transfer(TransferJob {
                            action_id: id.clone(),
                            filename: box_filename(&model.filename),
                            folder: model.folder,
                            url: model.url,
                            sha256: model.sha256,
                            size: model.size,
                        })),
                        Err(DomainError::NotFound) => None,
                        Err(e) => return Err(e),
                    }
                }
                Action::Compute(_) => continue,
            };
            // nothing that can ever be done: out of the way of the rest
            let Some(job) = job else {
                command.progress.fail(&DomainError::NotFound);
                commands.set_progress(&id, &command.progress).await?;
                continue;
            };
            let at = Timestamp(self.now.0 / 1_000);
            if let Err(e) = self.repos.worker().touch_activity(worker, at).await {
                tracing::warn!("worker {}: its activity was not recorded: {e}", worker.0);
            }
            return Ok(NextWorkResponse { job: Some(job) });
        }
        Ok(NextWorkResponse { job: None })
    }
}

#[cfg(test)]
mod tests {
    use domain::commands::{
        command::{ActionId, CommandDomain},
        network::{ModelDst, ModelSrc, NetworkArgs},
        transfer::ResolvedModel,
    };
    use pkg::{
        auth::claims::{WorkerClaims, WorkerId},
        civitai::typing::ModelCategory,
        id::{InferenceModelId, TraceFlag, TraceId},
        types::{strings::URL, unit::Generation},
    };

    use super::*;
    use crate::application::ports::{
        clients::model_resolver::MockModelResolver,
        repository::{agent_command::MockAgentCommandRepository, worker::MockWorkerRepository},
    };
    use crate::application::usecases::hq::commands::inference::fixtures;

    struct Repos(MockWorkerRepository, MockAgentCommandRepository);

    impl HasWorker for Repos {
        type Worker = MockWorkerRepository;
        fn worker(&self) -> &Self::Worker {
            &self.0
        }
    }

    impl HasAgentCommand for Repos {
        type AgentCommand = MockAgentCommandRepository;
        fn agent_command(&self) -> &Self::AgentCommand {
            &self.1
        }
    }

    struct Clients(MockModelResolver);

    impl HasModelResolver for Clients {
        type Resolver = MockModelResolver;
        fn model_resolver(&self) -> &Self::Resolver {
            &self.0
        }
    }

    fn worker() -> Context {
        let claims = WorkerClaims {
            worker: WorkerId("dash1".into()),
            generation: Generation(1),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::for_worker(
            claims,
            TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4()),
        )
    }

    fn download(id: &str, priority: u64) -> CommandDomain {
        let dst = serde_json::from_value(serde_json::json!({"forward": false, "path": "m/"}));
        let args = NetworkArgs::new(
            ModelSrc::Civitai(InferenceModelId(priority as u32)),
            ModelDst::Local(dst.unwrap()),
        );
        CommandDomain::network(ActionId(id.into()), args, priority)
    }

    /// lists `commands`, and reads each back as it is
    fn queue(commands: Vec<CommandDomain>) -> MockAgentCommandRepository {
        let mut repo = MockAgentCommandRepository::new();
        let listed = commands.clone();
        repo.expect_by_stage()
            .returning(move |_, _| Ok(listed.clone()));
        repo.expect_get().returning(move |id| {
            Ok(commands
                .iter()
                .find(|c| c.action_id == *id)
                .unwrap()
                .clone())
        });
        repo
    }

    fn model() -> ResolvedModel {
        ResolvedModel {
            version: InferenceModelId(2),
            filename: "a-b.safetensors".into(),
            folder: ModelCategory::Loras,
            url: URL("https://cdn/x".into()),
            sha256: None,
            size: Some(3),
        }
    }

    fn touched(times: usize) -> MockWorkerRepository {
        let mut repo = MockWorkerRepository::new();
        repo.expect_touch_activity()
            .times(times)
            .returning(|_, _| Ok(()));
        repo
    }

    async fn exec(repos: Repos, resolver: MockModelResolver) -> Option<Job> {
        NextWorkSvc::new(&repos, &Clients(resolver), &worker(), TimestampMS(1_000))
            .exec()
            .await
            .unwrap()
            .job
    }

    #[tokio::test]
    async fn an_empty_queue_is_no_job_and_no_activity() {
        let repos = Repos(touched(0), queue(vec![]));
        assert!(exec(repos, MockModelResolver::new()).await.is_none());
    }

    #[tokio::test]
    async fn a_version_civitai_lacks_is_failed_and_the_next_one_is_given() {
        let mut commands = queue(vec![download("gone", 1), download("here", 2)]);
        commands
            .expect_set_progress()
            .withf(|id, progress| id.0 == "gone" && progress.is_failed())
            .once()
            .returning(|_, _| Ok(download("gone", 1)));
        let mut resolver = MockModelResolver::new();
        resolver.expect_resolve().returning(|version| {
            if version.0 == 1 {
                Err(DomainError::NotFound)
            } else {
                Ok(model())
            }
        });
        let Some(Job::Transfer(job)) = exec(Repos(touched(1), commands), resolver).await else {
            panic!("a download is expected")
        };
        assert_eq!(job.action_id.0, "here");
        assert_eq!(job.filename, "a-b.safetensors");
    }

    #[tokio::test]
    async fn a_batch_gives_its_next_task_alone() {
        let task = fixtures::t2i_task("anima.safetensors");
        let mut batch = CommandDomain::inference(
            ActionId("batch".into()),
            vec![task.clone(), task],
            1,
            Timestamp(5),
        )
        .unwrap();
        batch.progress.increment();
        let expected = prompt_id(&batch, 1).0;
        let repos = Repos(touched(1), queue(vec![batch, download("later", 2)]));
        let Some(Job::Inference(job)) = exec(repos, MockModelResolver::new()).await else {
            panic!("a task is expected")
        };
        assert_eq!((job.action_id.0.as_str(), job.step), ("batch", 1));
        assert_eq!(job.prompt_id, expected);
    }

    #[tokio::test]
    async fn any_other_error_is_returned_and_changes_nothing() {
        let mut resolver = MockModelResolver::new();
        resolver
            .expect_resolve()
            .returning(|_| Err(DomainError::RateLimited));
        let repos = Repos(touched(0), queue(vec![download("a", 1)]));
        let result = NextWorkSvc::new(&repos, &Clients(resolver), &worker(), TimestampMS(0))
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::RateLimited)));
    }
}

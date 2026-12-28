use domain::{
    commands::command::{Action, CommandStage},
    ctx::Context,
    errors::DomainError,
    storyboard::prepared::Prepared,
};
use dto::resources::{
    work::{FinishWorkPayload, FinishWorkResponse},
    ws::ServerMessage,
};
use pkg::{
    auth::{attribution::Attribution, claims::Username},
    macros::{trait_clients, trait_repos},
    types::time::{Timestamp, TimestampMS},
};

use crate::application::{
    ports::{
        clients::{
            attribution::AttributionSigner,
            container::{HasAttributionSigner, HasPush},
        },
        repository::{
            agent_command::AgentCommandRepository,
            container::{HasAgentCommand, HasWorker, HasWsConnection},
            error::RepositoryError,
            worker::WorkerRepository,
        },
        usecase::UsecaseAPI,
    },
    usecases::ws::notify::send_to_room,
};

trait_repos!(
    FinishWorkRepos,
    HasWorker,
    HasAgentCommand,
    HasWsConnection
);
trait_clients!(FinishWorkClients, HasPush, HasAttributionSigner);

/// the most of a worker's error that is sent to a browser
const MAX_SENT_ERROR: usize = 300;

/// `POST /hq/work/finish`, a worker route: only `ctx.worker()`.
///
/// No error: the command moves one step on (a download has one step, a batch one per task). With
/// one: it is failed, with that text.
///
/// Idempotent: a command that is no longer in progress (finished already, cancelled, gone), or
/// whose next step is not `step`, is left as it is and the answer is still success, so a worker
/// can simply send it again.
///
/// A compute command is never a worker's to finish.
///
/// A failed generation is also told to whoever queued it (`ServerMessage::JobFailed`), read from
/// the proof in the task's `output_stem`. A download has no owner, so nobody is told. A message
/// that can't be sent is only logged: the failure is on the command either way.
pub struct FinishWorkSvc<'a, R: FinishWorkRepos, C: FinishWorkClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: FinishWorkPayload,
    now: TimestampMS,
}

impl<'a, R: FinishWorkRepos, C: FinishWorkClients> FinishWorkSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: FinishWorkPayload,
        now: TimestampMS,
    ) -> Self {
        Self {
            repos,
            clients,
            ctx,
            payload,
            now,
        }
    }

    /// who queued `task`, if the api's proof of it is on it
    fn owner(&self, task: &Prepared) -> Option<Username> {
        let stem = task.output_stem.as_deref()?;
        // a proof is read from a file name, so as ComfyUI would name one
        let proof = Attribution::from_file_name(&format!("{stem}_00001_.png"))?;
        self.clients
            .attribution_signer()
            .verify(&proof)
            .then_some(proof.username)
    }

    async fn tell_owner(&self, task: &Prepared, why: &str) {
        let Some(owner) = self.owner(task) else {
            return;
        };
        let message = ServerMessage::JobFailed {
            action_id: self.payload.action_id.clone(),
            draft_id: task.draft_id.clone(),
            error: why.chars().take(MAX_SENT_ERROR).collect(),
        };
        let now = Timestamp(self.now.0 / 1_000);
        if let Err(e) = send_to_room(self.repos, self.clients, &owner, &message, now).await {
            tracing::warn!("{owner} was not told of a failed job: {e}");
        }
    }
}

impl<R: FinishWorkRepos, C: FinishWorkClients> UsecaseAPI<FinishWorkResponse>
    for FinishWorkSvc<'_, R, C>
{
    async fn exec(&self) -> Result<FinishWorkResponse, DomainError> {
        let worker = self.ctx.worker().ok_or(DomainError::NotAllowed(
            "only a worker can finish work".into(),
        ))?;
        let commands = self.repos.agent_command();
        let mut command = match commands.get(&self.payload.action_id).await {
            Ok(command) => command,
            Err(RepositoryError::NotFound(_)) => return Ok(FinishWorkResponse {}),
            Err(e) => return Err(e.into()),
        };
        if command.stage != CommandStage::InProgress
            || command.progress.next_index() != self.payload.step
        {
            return Ok(FinishWorkResponse {});
        }
        if matches!(command.action, Action::Compute(_)) {
            return Err(DomainError::NotAllowed(
                "a worker can't finish a compute command".into(),
            ));
        }
        match &self.payload.error {
            None => command.progress.increment(),
            Some(why) => command
                .progress
                .fail(&DomainError::UnknownError(why.clone())),
        }
        commands
            .set_progress(&self.payload.action_id, &command.progress)
            .await?;
        if let (Some(why), Action::InferenceT2I(batch)) = (&self.payload.error, &command.action) {
            if let Some(task) = batch.tasks.get(self.payload.step) {
                self.tell_owner(task, why).await;
            }
        }
        let at = Timestamp(self.now.0 / 1_000);
        if let Err(e) = self.repos.worker().touch_activity(worker, at).await {
            tracing::warn!("worker {}: its activity was not recorded: {e}", worker.0);
        }
        Ok(FinishWorkResponse {})
    }
}

#[cfg(test)]
mod tests {
    use domain::commands::{
        command::{ActionId, CommandDomain},
        compute::{ComputeArgs, ComputeCommand, ComputeInstanceID, ComputeRegion},
        network::{ModelDst, ModelSrc, NetworkArgs},
    };
    use pkg::{
        auth::claims::{WorkerClaims, WorkerId},
        id::{InferenceModelId, TraceFlag, TraceId},
        types::unit::Generation,
    };

    use super::*;
    use crate::application::{
        ports::{
            clients::push::{Delivery, MockPushClient},
            repository::{
                agent_command::MockAgentCommandRepository, worker::MockWorkerRepository,
                ws_connection::MockWsConnectionRepository,
            },
        },
        usecases::hq::commands::inference::fixtures::{signer, t2i_task},
    };
    use domain::ws::{ConnectionId, WsConnection};
    use pkg::auth::claims::Username;

    struct Repos(
        MockWorkerRepository,
        MockAgentCommandRepository,
        MockWsConnectionRepository,
    );

    impl HasWsConnection for Repos {
        type WsConnection = MockWsConnectionRepository;
        fn ws_connection(&self) -> &Self::WsConnection {
            &self.2
        }
    }

    struct Clients(MockPushClient, crate::infras::attribution::HmacAttribution);

    impl HasPush for Clients {
        type Push = MockPushClient;
        fn push(&self) -> &Self::Push {
            &self.0
        }
    }

    impl HasAttributionSigner for Clients {
        type Signer = crate::infras::attribution::HmacAttribution;
        fn attribution_signer(&self) -> &Self::Signer {
            &self.1
        }
    }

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

    fn download() -> CommandDomain {
        let dst = serde_json::from_value(serde_json::json!({"forward": false, "path": "m/"}));
        let args = NetworkArgs::new(
            ModelSrc::Civitai(InferenceModelId(1)),
            ModelDst::Local(dst.unwrap()),
        );
        CommandDomain::network(ActionId("a".into()), args, 1)
    }

    /// `written` is whether the command is expected to be completed (`Some(false)`: failed)
    async fn exec(
        command: CommandDomain,
        error: Option<&str>,
        written: Option<bool>,
    ) -> Result<FinishWorkResponse, DomainError> {
        let mut commands = MockAgentCommandRepository::new();
        commands
            .expect_get()
            .returning(move |_| Ok(command.clone()));
        let mut workers = MockWorkerRepository::new();
        if let Some(completed) = written {
            commands
                .expect_set_progress()
                .withf(move |_, p| p.is_done() == completed && p.is_failed() != completed)
                .once()
                .returning(|_, _| Ok(download()));
            workers
                .expect_touch_activity()
                .once()
                .returning(|_, _| Ok(()));
        }
        let claims = WorkerClaims {
            worker: WorkerId("dash1".into()),
            generation: Generation(1),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        let ctx = Context::for_worker(claims, trace());
        let payload = FinishWorkPayload {
            action_id: ActionId("a".into()),
            step: 0,
            error: error.map(str::to_string),
        };
        // a download has no owner: neither mock of these expects a call
        let repos = Repos(workers, commands, MockWsConnectionRepository::new());
        let clients = Clients(MockPushClient::new(), signer());
        FinishWorkSvc::new(&repos, &clients, &ctx, payload, TimestampMS(0))
            .exec()
            .await
    }

    fn trace() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    /// Fails a one-task batch whose task has `output_stem`, and gives what was pushed.
    async fn pushed_for(output_stem: String) -> Vec<String> {
        let mut task = t2i_task("anima.safetensors");
        task.output_stem = Some(output_stem);
        let command =
            CommandDomain::inference(ActionId("a".into()), vec![task], 1, Timestamp(0)).unwrap();
        let mut commands = MockAgentCommandRepository::new();
        let read = command.clone();
        commands.expect_get().returning(move |_| Ok(read.clone()));
        commands
            .expect_set_progress()
            .returning(move |_, _| Ok(command.clone()));
        let mut workers = MockWorkerRepository::new();
        workers.expect_touch_activity().returning(|_, _| Ok(()));
        let mut connections = MockWsConnectionRepository::new();
        connections.expect_by_user().returning(|name| {
            Ok(vec![WsConnection {
                connection_id: ConnectionId("c".into()),
                username: name.clone(),
                expire_at: Timestamp(100),
            }])
        });
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut push = MockPushClient::new();
        push.expect_enabled().return_const(true);
        let kept = sent.clone();
        push.expect_post().returning(move |_, body| {
            kept.lock()
                .unwrap()
                .push(String::from_utf8(body.to_vec()).unwrap());
            Ok(Delivery::Sent)
        });
        let claims = WorkerClaims {
            worker: WorkerId("dash1".into()),
            generation: Generation(1),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        let ctx = Context::for_worker(claims, trace());
        let payload = FinishWorkPayload {
            action_id: ActionId("a".into()),
            step: 0,
            error: Some("out of memory".into()),
        };
        let repos = Repos(workers, commands, connections);
        let clients = Clients(push, signer());
        FinishWorkSvc::new(&repos, &clients, &ctx, payload, TimestampMS(0))
            .exec()
            .await
            .unwrap();
        let sent = sent.lock().unwrap().clone();
        sent
    }

    #[tokio::test]
    async fn a_failed_task_is_told_to_whoever_queued_it() {
        let stem = signer()
            .sign(&Username("alice".into()), Timestamp(0))
            .file_stem();
        let sent = pushed_for(stem).await;
        assert_eq!(
            sent,
            [r#"{"msg":"jobFailed","action_id":"a","error":"out of memory"}"#]
        );
    }

    #[tokio::test]
    async fn a_proof_the_api_did_not_make_tells_nobody() {
        let forged = format!("alice-0-{}", "0".repeat(64));
        assert!(pushed_for(forged).await.is_empty());
    }

    #[tokio::test]
    async fn no_error_completes_it_and_an_error_fails_it() {
        assert!(exec(download(), None, Some(true)).await.is_ok());
        assert!(exec(download(), Some("disk full"), Some(false))
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn one_no_longer_in_progress_is_left_as_it_is() {
        let mut done = download();
        done.stage = CommandStage::Cancelled;
        assert!(exec(done, None, None).await.is_ok());
    }

    #[tokio::test]
    async fn a_step_that_is_not_the_next_one_changes_nothing() {
        let mut moved_on = download();
        moved_on.progress.increment();
        moved_on.stage = CommandStage::InProgress;
        assert!(exec(moved_on, None, None).await.is_ok());
    }

    #[tokio::test]
    async fn a_compute_command_is_not_a_workers_to_finish() {
        let mut command = download();
        command.action = Action::Compute(ComputeArgs {
            instance_id: ComputeInstanceID("i-1".into()),
            command: ComputeCommand::Stop,
            region: ComputeRegion::AWSUsEast1,
        });
        let result = exec(command, None, None).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

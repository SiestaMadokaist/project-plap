use domain::{
    commands::command::{Action, CommandStage},
    ctx::Context,
    errors::DomainError,
};
use dto::resources::work::{FinishWorkPayload, FinishWorkResponse};
use pkg::{
    macros::trait_repos,
    types::time::{Timestamp, TimestampMS},
};

use crate::application::ports::{
    repository::{
        agent_command::AgentCommandRepository,
        container::{HasAgentCommand, HasWorker},
        error::RepositoryError,
        worker::WorkerRepository,
    },
    usecase::UsecaseAPI,
};

trait_repos!(FinishWorkRepos, HasWorker, HasAgentCommand);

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
pub struct FinishWorkSvc<'a, R: FinishWorkRepos> {
    repos: &'a R,
    ctx: &'a Context,
    payload: FinishWorkPayload,
    now: TimestampMS,
}

impl<'a, R: FinishWorkRepos> FinishWorkSvc<'a, R> {
    pub fn new(
        repos: &'a R,
        ctx: &'a Context,
        payload: FinishWorkPayload,
        now: TimestampMS,
    ) -> Self {
        Self {
            repos,
            ctx,
            payload,
            now,
        }
    }
}

impl<R: FinishWorkRepos> UsecaseAPI<FinishWorkResponse> for FinishWorkSvc<'_, R> {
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
    use crate::application::ports::repository::{
        agent_command::MockAgentCommandRepository, worker::MockWorkerRepository,
    };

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
        let ctx = Context::for_worker(
            claims,
            TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4()),
        );
        let payload = FinishWorkPayload {
            action_id: ActionId("a".into()),
            step: 0,
            error: error.map(str::to_string),
        };
        FinishWorkSvc::new(&Repos(workers, commands), &ctx, payload, TimestampMS(0))
            .exec()
            .await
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

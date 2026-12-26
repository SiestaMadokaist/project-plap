use domain::{commands::command::CommandDomain, ctx::Context, errors::DomainError};
use dto::resources::inference::{QueueInferencePayload, QueueInferenceResponse};
use pkg::{macros::trait_repos, types::time::Timestamp};

use super::inference::{check_tasks, load_user, InferenceChecks};
use crate::application::ports::{
    repository::{
        agent_command::AgentCommandRepository,
        container::{HasAgentCommand, HasSavedModel, HasUser},
    },
    usecase::UsecaseAPI,
};

trait_repos!(QueueInferenceRepos, HasAgentCommand, HasUser, HasSavedModel);

/// Puts a batch of tasks in the agent queue as one command, for the worker to run one by one.
/// Any task can be queued, text to image or i2v.
pub struct QueueInferenceSvc<'a, R: QueueInferenceRepos, C: InferenceChecks> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: QueueInferencePayload,
    now: Timestamp,
}

impl<'a, R: QueueInferenceRepos, C: InferenceChecks> QueueInferenceSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: QueueInferencePayload,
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
}

impl<R: QueueInferenceRepos, C: InferenceChecks> UsecaseAPI<QueueInferenceResponse>
    for QueueInferenceSvc<'_, R, C>
{
    async fn exec(&self) -> Result<QueueInferenceResponse, DomainError> {
        let user = load_user(self.repos, self.ctx).await?;
        // checked now, and read again by the worker when it runs them
        let tasks = check_tasks(self.clients, &user, &self.payload.tasks, self.now)
            .await?
            .into_iter()
            .map(|checked| checked.task)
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
        Ok(QueueInferenceResponse { command })
    }
}

#[cfg(test)]
mod tests {
    use domain::commands::command::{Action, ActionId};
    use pkg::types::unit::Index0;

    use super::*;
    use crate::application::{
        ports::repository::{
            agent_command::MockAgentCommandRepository, error::RepositoryError,
            saved_model::MockSavedModelRepository, user::MockUserRepository,
        },
        usecases::hq::commands::inference::fixtures::*,
    };

    struct MockRepos {
        agent_command: MockAgentCommandRepository,
        user: MockUserRepository,
        saved: MockSavedModelRepository,
    }

    impl HasSavedModel for MockRepos {
        type SavedModel = MockSavedModelRepository;
        fn saved_model(&self) -> &Self::SavedModel {
            &self.saved
        }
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

    /// repos where alice is `found`, and the queue is `agent_command`
    fn repos(
        found: Option<domain::user::User>,
        agent_command: MockAgentCommandRepository,
    ) -> MockRepos {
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
            saved: nothing_saved(),
        }
    }

    fn nothing_saved() -> MockSavedModelRepository {
        let mut saved = MockSavedModelRepository::new();
        saved.expect_list().returning(|_| Ok(vec![]));
        saved
    }

    fn unused_queue() -> MockAgentCommandRepository {
        let mut queue = MockAgentCommandRepository::new();
        queue.expect_insert_new().never();
        queue
    }

    async fn queue(
        repos: &MockRepos,
        clients: &Clients,
        ctx: &Context,
        tasks: Vec<domain::storyboard::prepared::Prepared>,
    ) -> Result<QueueInferenceResponse, DomainError> {
        let payload = QueueInferencePayload {
            action_id: ActionId("action".into()),
            tasks,
            priority: 1,
        };
        QueueInferenceSvc::new(repos, clients, ctx, payload, Timestamp(100))
            .exec()
            .await
    }

    #[tokio::test]
    async fn queues_one_step_per_task_whatever_its_kind() -> Result<(), DomainError> {
        let mut queue_repo = MockAgentCommandRepository::new();
        queue_repo
            .expect_insert_new()
            .once()
            .withf(|command| match &command.action {
                Action::InferenceT2I(args) => {
                    args.tasks.len() == 2
                        // the picks stay with the tasks, and each carries its proof
                        && args.tasks[0].models == picked("image", "anima.safetensors")
                        && args.tasks[0].output_stem.is_some()
                        && args.tasks[1].models == picked("video", "ltx.safetensors")
                        && args.tasks[1].output_stem.is_some()
                }
                _ => false,
            })
            .returning(|command| Ok(command.action_id));
        let repos = repos(Some(user()), queue_repo);
        let tasks = vec![t2i_task("anima.safetensors"), i2v_task()];
        let queued = queue(&repos, &Clients::with_workflows(), &alice(), tasks).await?;
        let value = serde_json::to_value(&queued.command)?;
        assert_eq!(value["progress"]["total"], serde_json::json!(Index0(2)));
        assert_eq!(queued.command.created_at, Timestamp(100));
        Ok(())
    }

    #[tokio::test]
    async fn a_refused_task_queues_nothing() {
        // a pick she may not run (and no model of hers is `sdxl` for the anima slot)
        let repos = repos(Some(user()), unused_queue());
        let tasks = vec![t2i_task("sdxl.safetensors")];
        let result = queue(&repos, &Clients::with_workflows(), &alice(), tasks).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
        // no tasks
        let repos = repos_none();
        let result = queue(&repos, &Clients::unused(), &alice(), vec![]).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    fn repos_none() -> MockRepos {
        repos(Some(user()), unused_queue())
    }

    #[tokio::test]
    async fn a_guest_cannot_queue() {
        let repos = MockRepos {
            agent_command: unused_queue(),
            user: MockUserRepository::new(),
            saved: nothing_saved(),
        };
        let guest = Context::guest(trace_id());
        let tasks = vec![t2i_task("anima.safetensors")];
        let result = queue(&repos, &Clients::unused(), &guest, tasks).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn an_unknown_user_cannot_queue() {
        let repos = repos(None, unused_queue());
        let tasks = vec![t2i_task("anima.safetensors")];
        let result = queue(&repos, &Clients::unused(), &alice(), tasks).await;
        assert!(matches!(result, Err(DomainError::NotFound)));
    }

    #[tokio::test]
    async fn taken_action_id_is_a_conflict() {
        let mut queue_repo = MockAgentCommandRepository::new();
        queue_repo
            .expect_insert_new()
            .returning(|_| Err(RepositoryError::Conflict("taken".into())));
        let repos = repos(Some(user()), queue_repo);
        let tasks = vec![t2i_task("anima.safetensors")];
        let result = queue(&repos, &Clients::with_workflows(), &alice(), tasks).await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }
}

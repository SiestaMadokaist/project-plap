use domain::{commands::command::CommandDomain, errors::DomainError};
use dto::resources::inference::{PushInferencePayload, PushInferenceResponse};
use pkg::{macros::trait_repos, types::time::Timestamp};

use crate::application::ports::{
    repository::{agent_command::AgentCommandRepository, container::HasAgentCommand},
    usecase::UsecaseAPI,
};

trait_repos!(PushInferenceRepos, HasAgentCommand);

/// insert a new inference command into the agent queue.
pub struct PushInferenceSvc<'a, R: PushInferenceRepos> {
    repos: &'a R,
    payload: PushInferencePayload,
    now: Timestamp,
}

impl<'a, R: PushInferenceRepos> PushInferenceSvc<'a, R> {
    pub fn new(repos: &'a R, payload: PushInferencePayload, now: Timestamp) -> Self {
        Self {
            repos,
            payload,
            now,
        }
    }
}

impl<R: PushInferenceRepos> UsecaseAPI<PushInferenceResponse> for PushInferenceSvc<'_, R> {
    async fn exec(&self) -> Result<PushInferenceResponse, DomainError> {
        let command = CommandDomain::inference(
            self.payload.action_id.clone(),
            self.payload.tasks.clone(),
            self.payload.priority,
            self.now,
        )?;
        self.repos
            .agent_command()
            .insert_new(command.clone())
            .await?;
        Ok(PushInferenceResponse { command })
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        commands::command::{Action, ActionId},
        storyboard::{inference::InferenceArgs, prepared::Prepared},
    };
    use pkg::{
        prompt::{base::Compiled, evaluated::Evaluated},
        types::{
            time::Second,
            unit::{Counter, Index0},
        },
    };

    use super::*;
    use crate::application::ports::repository::{
        agent_command::MockAgentCommandRepository, error::RepositoryError,
    };

    struct MockRepos {
        agent_command: MockAgentCommandRepository,
    }

    impl HasAgentCommand for MockRepos {
        type AgentCommand = MockAgentCommandRepository;
        fn agent_command(&self) -> &Self::AgentCommand {
            &self.agent_command
        }
    }

    fn task() -> Prepared {
        Prepared {
            wf_path: None,
            checkpoint: String::new(),
            evaluated: Evaluated::new(Compiled("a scene".into())),
            args: InferenceArgs::LTX(domain::storyboard::inference::I2V {
                duration: Second(10),
                fps: Counter(20),
                image_ref: None,
            }),
        }
    }

    fn payload(tasks: Vec<Prepared>) -> PushInferencePayload {
        PushInferencePayload {
            action_id: ActionId("action".into()),
            tasks,
            priority: 1,
        }
    }

    #[tokio::test]
    async fn queues_one_step_per_task() -> Result<(), DomainError> {
        let mut agent_command = MockAgentCommandRepository::new();
        agent_command
            .expect_insert_new()
            .times(1)
            .withf(|command| {
                matches!(&command.action, Action::InferenceT2I(args) if args.tasks.len() == 2)
            })
            .returning(|command| Ok(command.action_id));
        let repos = MockRepos { agent_command };
        let usecase = PushInferenceSvc::new(&repos, payload(vec![task(), task()]), Timestamp(100));
        let command = usecase.exec().await?.command;
        let value = serde_json::to_value(&command)?;
        assert_eq!(value["progress"]["total"], serde_json::json!(Index0(2)));
        assert_eq!(value["progress"]["progress"], serde_json::json!(Index0(0)));
        assert_eq!(command.created_at, Timestamp(100));
        Ok(())
    }

    #[tokio::test]
    async fn rejects_empty_tasks() {
        let mut agent_command = MockAgentCommandRepository::new();
        agent_command.expect_insert_new().never();
        let repos = MockRepos { agent_command };
        let usecase = PushInferenceSvc::new(&repos, payload(vec![]), Timestamp(100));
        let result = usecase.exec().await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn taken_action_id_is_a_conflict() {
        let mut agent_command = MockAgentCommandRepository::new();
        agent_command
            .expect_insert_new()
            .returning(|_| Err(RepositoryError::Conflict("taken".into())));
        let repos = MockRepos { agent_command };
        let usecase = PushInferenceSvc::new(&repos, payload(vec![task()]), Timestamp(100));
        let result = usecase.exec().await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }
}

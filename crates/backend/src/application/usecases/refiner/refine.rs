use domain::{commands::command::CommandStage, errors::DomainError};
use dto::resources::refiner::{RefinePayload, RefineResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    prompt::base::Compiled,
};

use crate::application::ports::{
    clients::{container::HasRefiner, refiner::RefinerClient},
    repository::{agent_command::AgentCommandRepository, container::HasAgentCommand},
    usecase::UsecaseAPI,
};

trait_clients!(RefineClients, HasRefiner);
trait_repos!(RefineRepos, HasAgentCommand);

pub struct RefineSvc<'a, R: RefineRepos, C: RefineClients> {
    repos: &'a R,
    clients: &'a C,
    payload: RefinePayload,
}

impl<'a, R: RefineRepos, C: RefineClients> RefineSvc<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, payload: RefinePayload) -> Self {
        Self {
            repos,
            clients,
            payload,
        }
    }

    /// The refiner (ollama) runs on the same GPU as ComfyUI, so it must stay out of the
    /// way while any command is queued or running. Failing to find out counts as busy:
    /// better a refused refine than one that stalls a running batch.
    async fn assert_gpu_free(&self) -> Result<(), DomainError> {
        let busy = self
            .repos
            .agent_command()
            .by_stage(CommandStage::InProgress, 1)
            .await
            .map_err(|e| DomainError::Disconnected(e.to_string()))?;
        if busy.is_empty() {
            Ok(())
        } else {
            Err(DomainError::GPUInUse)
        }
    }
}

impl<R: RefineRepos, C: RefineClients> UsecaseAPI<RefineResponse> for RefineSvc<'_, R, C> {
    async fn exec(&self) -> Result<RefineResponse, DomainError> {
        let scene = self.payload.scene.0.trim();
        if scene.is_empty() {
            return Err(DomainError::ValidationError(
                "scene must not be empty".into(),
            ));
        }
        self.assert_gpu_free().await?;
        let prompt = self
            .clients
            .refiner()
            .refine(self.payload.medium, scene)
            .await?;
        Ok(RefineResponse {
            prompt: Compiled(prompt),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::application::ports::{
        clients::refiner::MockRefinerClient,
        repository::{agent_command::MockAgentCommandRepository, error::RepositoryError},
    };
    use domain::{
        commands::command::{ActionId, CommandDomain},
        storyboard::{
            inference::{InferenceArgs, Medium, T2I},
            prepared::Prepared,
        },
    };
    use pkg::{
        prompt::evaluated::Evaluated,
        types::{
            time::Timestamp,
            unit::{Counter, Px},
        },
    };

    use super::*;

    struct Clients(MockRefinerClient);

    impl HasRefiner for Clients {
        type Refiner = MockRefinerClient;
        fn refiner(&self) -> &Self::Refiner {
            &self.0
        }
    }

    struct Repos(MockAgentCommandRepository);

    impl HasAgentCommand for Repos {
        type AgentCommand = MockAgentCommandRepository;
        fn agent_command(&self) -> &Self::AgentCommand {
            &self.0
        }
    }

    fn payload(scene: &str, medium: Medium) -> RefinePayload {
        RefinePayload {
            scene: Compiled(scene.into()),
            medium,
        }
    }

    /// a queue whose `by_stage(InProgress, 1)` answers `answer`
    fn queue(answer: Result<Vec<CommandDomain>, RepositoryError<ActionId>>) -> Repos {
        let mut repo = MockAgentCommandRepository::new();
        repo.expect_by_stage()
            .withf(|stage, limit| matches!(stage, CommandStage::InProgress) && *limit == 1)
            .once()
            .return_once(move |_, _| answer);
        Repos(repo)
    }

    fn running_command() -> CommandDomain {
        let task = Prepared {
            output_stem: None,
            workflow: None,
            models: Default::default(),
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
        // a new command starts out in progress
        CommandDomain::inference(ActionId("action".into()), vec![task], 1, Timestamp(100))
            .expect("has a task")
    }

    #[tokio::test]
    async fn refines_for_the_requested_medium_when_the_queue_is_empty() -> Result<(), DomainError> {
        for medium in [Medium::Image, Medium::Video] {
            let mut refiner = MockRefinerClient::new();
            refiner
                .expect_refine()
                .withf(move |m, scene| *m == medium && scene == "a scene")
                .once()
                .returning(|_, _| Ok("refined".into()));
            let (repos, clients) = (queue(Ok(vec![])), Clients(refiner));
            let svc = RefineSvc::new(&repos, &clients, payload("  a scene \n", medium));
            assert_eq!(svc.exec().await?.prompt.0, "refined");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_command_in_progress_refuses_without_asking_the_refiner() {
        let mut refiner = MockRefinerClient::new();
        refiner.expect_refine().never();
        let (repos, clients) = (queue(Ok(vec![running_command()])), Clients(refiner));
        let result = RefineSvc::new(&repos, &clients, payload("a scene", Medium::Image))
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::GPUInUse)));
    }

    #[tokio::test]
    async fn not_knowing_the_queue_refuses_too() {
        let mut refiner = MockRefinerClient::new();
        refiner.expect_refine().never();
        let down = RepositoryError::Disconnected("dynamodb is down".into());
        let (repos, clients) = (queue(Err(down)), Clients(refiner));
        let result = RefineSvc::new(&repos, &clients, payload("a scene", Medium::Image))
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::Disconnected(_))));
    }

    #[tokio::test]
    async fn blank_scene_is_rejected_before_looking_at_the_queue() {
        let mut refiner = MockRefinerClient::new();
        refiner.expect_refine().never();
        // a repo without expectations panics if it is asked anything
        let (repos, clients) = (Repos(MockAgentCommandRepository::new()), Clients(refiner));
        let result = RefineSvc::new(&repos, &clients, payload(" \n", Medium::Image))
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }
}

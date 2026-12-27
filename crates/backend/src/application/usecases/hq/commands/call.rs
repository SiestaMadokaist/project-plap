use domain::{ctx::Context, errors::DomainError};
use dto::resources::inference::{CallInferencePayload, CallInferenceResponse};
use pkg::{macros::trait_repos, types::time::Timestamp};

use super::inference::{check_tasks, load_user, InferenceChecks};
use crate::application::ports::{
    clients::{container::HasDiffusion, diffusions::PromptId},
    repository::container::{HasSavedModel, HasUser},
    usecase::UsecaseAPI,
};

trait_repos!(CallInferenceRepos, HasUser, HasSavedModel);

/// Sends tasks straight to the GPU server, with no queue and no command to watch. Any task can be
/// called, text to image or i2v.
pub struct CallInferenceSvc<'a, R: CallInferenceRepos, C: InferenceChecks + HasDiffusion> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: CallInferencePayload,
    now: Timestamp,
}

impl<'a, R: CallInferenceRepos, C: InferenceChecks + HasDiffusion> CallInferenceSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: CallInferencePayload,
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

impl<R: CallInferenceRepos, C: InferenceChecks + HasDiffusion> UsecaseAPI<CallInferenceResponse>
    for CallInferenceSvc<'_, R, C>
{
    /// Every task is sent as it is read, so a failure in the middle leaves the earlier ones
    /// running: they can't be taken back.
    async fn exec(&self) -> Result<CallInferenceResponse, DomainError> {
        let user = load_user(self.repos, self.ctx).await?;
        let checked = check_tasks(self.clients, &user, &self.payload.tasks, self.now).await?;
        let mut prompt_ids = Vec::new();
        for checked in checked {
            let diffusion = self.clients.diffusion(checked.task.args.workflow_kind());
            let id = PromptId(uuid::Uuid::new_v4().to_string());
            diffusion
                .submit(&id, &checked.task, &checked.workflow)
                .await?;
            prompt_ids.push(id.0);
        }
        Ok(CallInferenceResponse { prompt_ids })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pkg::auth::attribution::Attribution;

    use super::*;
    use crate::application::ports::clients::attribution::AttributionSigner;
    use crate::application::{
        ports::{
            clients::diffusions::MockDiffusionClient,
            repository::{
                error::RepositoryError, saved_model::MockSavedModelRepository,
                user::MockUserRepository,
            },
        },
        usecases::hq::commands::inference::fixtures::*,
    };

    struct Repos(MockUserRepository, MockSavedModelRepository);

    impl HasUser for Repos {
        type User = MockUserRepository;
        fn user(&self) -> &Self::User {
            &self.0
        }
    }

    impl HasSavedModel for Repos {
        type SavedModel = MockSavedModelRepository;
        fn saved_model(&self) -> &Self::SavedModel {
            &self.1
        }
    }

    fn nothing_saved() -> MockSavedModelRepository {
        let mut saved = MockSavedModelRepository::new();
        saved.expect_list().returning(|_| Ok(vec![]));
        saved
    }

    fn alice_repo() -> Repos {
        let mut user_repo = MockUserRepository::new();
        user_repo
            .expect_get()
            .withf(|id| id.0 == "alice")
            .returning(|_| Ok(user()));
        Repos(user_repo, nothing_saved())
    }

    async fn call(
        repos: &Repos,
        clients: &Clients,
        ctx: &Context,
        tasks: Vec<domain::storyboard::prepared::Prepared>,
    ) -> Result<CallInferenceResponse, DomainError> {
        CallInferenceSvc::new(
            repos,
            clients,
            ctx,
            CallInferencePayload { tasks },
            Timestamp(100),
        )
        .exec()
        .await
    }

    #[tokio::test]
    async fn sends_every_task_straight_to_the_server_whatever_its_kind() -> Result<(), DomainError>
    {
        let mut clients = Clients::with_workflows();
        let mut diffusion = MockDiffusionClient::new();
        diffusion
            .expect_submit()
            .times(2)
            .withf(|id, task, workflow| {
                let proven = task.output_stem.as_deref().is_some_and(|stem| {
                    Attribution::from_file_name(&format!("{stem}_00001_.mp4"))
                        .is_some_and(|proof| proof.username.0 == "alice" && signer().verify(&proof))
                });
                // each carries the proof, and its own workflow
                proven
                    && uuid::Uuid::parse_str(&id.0).is_ok()
                    && match task.models.keys().next().map(String::as_str) {
                        Some("image") => workflow.meta.label == "Anima T2I",
                        Some("video") => workflow.meta.label == "LTX 2.3 I2V",
                        _ => false,
                    }
            })
            .returning(|_, _, _| Ok(()));
        clients.diffusion = Arc::new(diffusion);
        let tasks = vec![t2i_task("anima.safetensors"), i2v_task()];
        let sent = call(&alice_repo(), &clients, &alice(), tasks).await?;
        assert_eq!(sent.prompt_ids.len(), 2);
        assert_ne!(sent.prompt_ids[0], sent.prompt_ids[1]);
        Ok(())
    }

    #[tokio::test]
    async fn a_refused_task_sends_nothing() {
        // no submit expectations: sending panics
        let mut other_model = i2v_task();
        other_model.models = picked("video", "sdxl.safetensors");
        let result = call(
            &alice_repo(),
            &Clients::with_workflows(),
            &alice(),
            vec![other_model],
        )
        .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
        let result = call(&alice_repo(), &Clients::unused(), &alice(), vec![]).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn a_guest_or_an_unknown_user_cannot_call() {
        let guest = Context::guest(trace_id());
        let result = call(
            &Repos(MockUserRepository::new(), MockSavedModelRepository::new()),
            &Clients::unused(),
            &guest,
            vec![i2v_task()],
        )
        .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
        let mut none = MockUserRepository::new();
        none.expect_get()
            .returning(|id| Err(RepositoryError::NotFound(id.clone())));
        let result = call(&Repos(none, nothing_saved()), &Clients::unused(), &alice(), vec![i2v_task()]).await;
        assert!(matches!(result, Err(DomainError::NotFound)));
    }

    #[tokio::test]
    async fn a_server_that_cannot_be_reached_is_an_error() {
        let mut clients = Clients::with_workflows();
        let mut diffusion = MockDiffusionClient::new();
        diffusion
            .expect_submit()
            .returning(|_, _, _| Err(DomainError::HttpConnectionFailed("gpu is off".into())));
        clients.diffusion = Arc::new(diffusion);
        let result = call(&alice_repo(), &clients, &alice(), vec![i2v_task()]).await;
        assert!(matches!(result, Err(DomainError::HttpConnectionFailed(_))));
    }
}

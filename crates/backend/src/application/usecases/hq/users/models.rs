use domain::{ctx::Context, errors::DomainError};
use dto::resources::workflows::UserModelsResponse;
use pkg::macros::trait_repos;

use crate::application::{
    ports::{
        repository::container::{HasSavedModel, HasUser},
        usecase::UsecaseAPI,
    },
    usecases::hq::commands::inference::load_user,
};

trait_repos!(UserModelsRepos, HasUser, HasSavedModel);

/// The models the logged-in user may run: the ones they saved and the ones kept on their
/// account by hand, never someone else's.
pub struct UserModelsSvc<'a, R: UserModelsRepos> {
    repos: &'a R,
    ctx: &'a Context,
}

impl<'a, R: UserModelsRepos> UserModelsSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context) -> Self {
        Self { repos, ctx }
    }
}

impl<R: UserModelsRepos> UsecaseAPI<UserModelsResponse> for UserModelsSvc<'_, R> {
    async fn exec(&self) -> Result<UserModelsResponse, DomainError> {
        let user = load_user(self.repos, self.ctx).await?;
        Ok(UserModelsResponse {
            models: user.models,
        })
    }
}

#[cfg(test)]
mod tests {
    use domain::user::{AllowedModel, User};
    use pkg::{
        auth::claims::{AuthClaims, Username},
        comfy::workflow::template::Loader,
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, time::Timestamp},
    };

    use super::*;
    use crate::application::ports::repository::{
        error::RepositoryError, saved_model::MockSavedModelRepository, user::MockUserRepository,
    };
    use domain::saved_model::{SavedModel, SavedModelId};
    use pkg::{civitai::typing::ModelCategory, id::InferenceModelId};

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

    fn saved(version: u32, family: Option<&str>) -> SavedModel {
        SavedModel {
            id: SavedModelId::Civitai {
                version: InferenceModelId(version),
            },
            name: "A".into(),
            base_model: "Anima".into(),
            folder: ModelCategory::Loras,
            filename: Some(format!("{version}.safetensors")),
            family: family.map(str::to_string),
            page: None,
            size: None,
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn logged_in(name: &str) -> Context {
        let claims = AuthClaims {
            username: Username(name.into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    fn ltx() -> AllowedModel {
        AllowedModel {
            file: "ltx.safetensors".into(),
            loader: Loader::Checkpoint,
            family: "ltx".into(),
            saved: false,
        }
    }

    #[tokio::test]
    async fn lists_the_models_of_whoever_is_logged_in() -> Result<(), DomainError> {
        let mut repo = MockUserRepository::new();
        repo.expect_get()
            .withf(|id| id.0 == "alice")
            .once()
            .returning(|id| {
                Ok(User {
                    role: domain::user::Role::Creator,
                    attribution_ttl: None,
                    is_owner: false,
                    username: id.clone(),
                    activated_at: None,
                    address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
                    created_at: Timestamp(1),
                    last_login: None,
                    models: vec![ltx()],
                })
            });
        let mut mine = MockSavedModelRepository::new();
        mine.expect_list()
            .withf(|owner| owner.0 == "alice")
            .returning(|_| Ok(vec![saved(1, Some("anima")), saved(2, None)]));
        let listed = UserModelsSvc::new(&Repos(repo, mine), &logged_in("alice"))
            .exec()
            .await?;
        // the saved one without a family is not usable yet
        let anima = AllowedModel {
            file: "1.safetensors".into(),
            loader: Loader::Lora,
            family: "anima".into(),
            saved: true,
        };
        assert_eq!(listed.models, vec![ltx(), anima]);
        let wire = serde_json::to_value(&listed)?;
        assert_eq!(
            wire,
            serde_json::json!({"models": [
                {"file": "ltx.safetensors", "loader": "checkpoint", "family": "ltx"},
                {"file": "1.safetensors", "loader": "lora", "family": "anima", "saved": true},
            ]})
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_guest_or_an_unknown_user_has_none() {
        // a repository without expectations panics if asked
        let guest = Context::guest(trace_id());
        let nobody = Repos(MockUserRepository::new(), MockSavedModelRepository::new());
        let result = UserModelsSvc::new(&nobody, &guest)
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));

        let mut repo = MockUserRepository::new();
        repo.expect_get()
            .returning(|id| Err(RepositoryError::NotFound(id.clone())));
        let unknown = Repos(repo, MockSavedModelRepository::new());
        let result = UserModelsSvc::new(&unknown, &logged_in("bob"))
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotFound)));
    }
}

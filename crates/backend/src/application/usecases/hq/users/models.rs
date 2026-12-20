use domain::{ctx::Context, errors::DomainError};
use dto::resources::workflows::UserModelsResponse;
use pkg::macros::trait_repos;

use crate::application::ports::{
    repository::{container::HasUser, user::UserRepository},
    usecase::UsecaseAPI,
};

trait_repos!(UserModelsRepos, HasUser);

/// The models the logged-in user may run: their own list, never someone else's.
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
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let user = self.repos.user().get(&auth.username).await?;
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
    use crate::application::ports::repository::{error::RepositoryError, user::MockUserRepository};

    struct Repos(MockUserRepository);

    impl HasUser for Repos {
        type User = MockUserRepository;
        fn user(&self) -> &Self::User {
            &self.0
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
        let listed = UserModelsSvc::new(&Repos(repo), &logged_in("alice"))
            .exec()
            .await?;
        assert_eq!(listed.models, vec![ltx()]);
        let wire = serde_json::to_value(&listed)?;
        assert_eq!(
            wire,
            serde_json::json!({"models": [{"file": "ltx.safetensors", "loader": "checkpoint", "family": "ltx"}]})
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_guest_or_an_unknown_user_has_none() {
        // a repository without expectations panics if asked
        let guest = Context::guest(trace_id());
        let result = UserModelsSvc::new(&Repos(MockUserRepository::new()), &guest)
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));

        let mut repo = MockUserRepository::new();
        repo.expect_get()
            .returning(|id| Err(RepositoryError::NotFound(id.clone())));
        let result = UserModelsSvc::new(&Repos(repo), &logged_in("bob"))
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotFound)));
    }
}

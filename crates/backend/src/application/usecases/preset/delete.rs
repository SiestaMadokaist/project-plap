use domain::{ctx::Context, errors::DomainError};
use dto::{resources::presets::DeletePresetPayload, response::Placeholder};
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasPreset, preset::PresetRepository},
    usecase::UsecaseAPI,
};

trait_repos!(PresetDeleteRepo, HasPreset);

/// Deletes one of the logged-in user's presets. Safe to repeat: one that isn't there is `Ok`. A
/// story that was given the preset is not touched (a preset is copied onto scenes, not linked).
/// A guest is `NotAllowed`.
pub struct PresetDeleteSvc<'a, R: PresetDeleteRepo> {
    repos: &'a R,
    ctx: &'a Context,
    payload: DeletePresetPayload,
}

impl<'a, R: PresetDeleteRepo> PresetDeleteSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: DeletePresetPayload) -> Self {
        Self {
            repos,
            ctx,
            payload,
        }
    }
}

impl<R: PresetDeleteRepo> UsecaseAPI<Placeholder> for PresetDeleteSvc<'_, R> {
    async fn exec(&self) -> Result<Placeholder, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        self.repos
            .preset()
            .delete(&auth.username, &self.payload.0)
            .await?;
        Ok(Placeholder(200))
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::preset::{PresetCategory, PresetId, PresetName};
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::time::Timestamp,
    };

    use super::*;
    use crate::application::ports::repository::preset::MockPresetRepository;

    fn id(name: &str) -> PresetId {
        PresetId {
            category: PresetCategory("characters".into()),
            name: PresetName(name.into()),
        }
    }

    struct Repos(MockPresetRepository);
    impl HasPreset for Repos {
        type Preset = MockPresetRepository;
        fn preset(&self) -> &Self::Preset {
            &self.0
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn alice() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    fn payload() -> DeletePresetPayload {
        DeletePresetPayload(id("zongli"))
    }

    #[tokio::test]
    async fn deletes_the_asked_preset_of_the_logged_in_user() {
        let mut repo = MockPresetRepository::new();
        repo.expect_delete()
            .withf(|owner, name| {
                owner.0 == "alice" && name.name.0 == "zongli" && name.category.0 == "characters"
            })
            .once()
            .returning(|_, _| Ok(()));
        PresetDeleteSvc::new(&Repos(repo), &alice(), payload())
            .exec()
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_guest_deletes_nothing() {
        let guest = Context::guest(trace_id());
        let result = PresetDeleteSvc::new(&Repos(MockPresetRepository::new()), &guest, payload())
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

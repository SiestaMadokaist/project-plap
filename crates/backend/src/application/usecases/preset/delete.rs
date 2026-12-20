use domain::{ctx::Context, errors::DomainError};
use dto::{resources::presets::DeletePresetPayload, response::Placeholder};
use pkg::trait_repos;

use crate::application::ports::{repository::container::HasPreset, usecase::UsecaseAPI};

trait_repos!(PresetDeleteRepo, HasPreset);

/// Deletes one of the logged-in user's presets. Safe to repeat: one that isn't there is `Ok`. A
/// story that was given the preset is not touched (a preset is copied onto scenes, not linked).
/// A guest is `NotAllowed`.
pub struct PresetDeleteSvc<'a, R: PresetDeleteRepo> {
    #[allow(dead_code)] // skeleton: nothing reads the fields until exec is written
    repos: &'a R,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: DeletePresetPayload,
}

impl<'a, R: PresetDeleteRepo> PresetDeleteSvc<'a, R> {
    pub fn new(_repos: &'a R, _ctx: &'a Context, _payload: DeletePresetPayload) -> Self {
        todo!("presets: keep them")
    }
}

impl<R: PresetDeleteRepo> UsecaseAPI<Placeholder> for PresetDeleteSvc<'_, R> {
    async fn exec(&self) -> Result<Placeholder, DomainError> {
        todo!("presets: auth or NotAllowed, repo.delete(&auth.username, &name), Placeholder(200)")
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::preset::PresetName;
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::time::Timestamp,
    };

    use super::*;
    use crate::application::ports::repository::preset::MockPresetRepository;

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
        DeletePresetPayload(PresetName("zongli".into()))
    }

    #[tokio::test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    async fn deletes_the_asked_preset_of_the_logged_in_user() {
        let mut repo = MockPresetRepository::new();
        repo.expect_delete()
            .withf(|owner, name| owner.0 == "alice" && name.0 == "zongli")
            .once()
            .returning(|_, _| Ok(()));
        PresetDeleteSvc::new(&Repos(repo), &alice(), payload())
            .exec()
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    async fn a_guest_deletes_nothing() {
        let guest = Context::guest(trace_id());
        let result = PresetDeleteSvc::new(&Repos(MockPresetRepository::new()), &guest, payload())
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

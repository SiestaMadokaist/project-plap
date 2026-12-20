use domain::{ctx::Context, errors::DomainError};
use dto::resources::presets::{ReadPresetPayload, ReadPresetResponse};
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasPreset, preset::PresetRepository},
    usecase::UsecaseAPI,
};

trait_repos!(PresetReadRepo, HasPreset);

/// One of the logged-in user's presets. One that isn't there is `NotFound`; a guest is
/// `NotAllowed`.
pub struct PresetReadSvc<'a, R: PresetReadRepo> {
    repos: &'a R,
    ctx: &'a Context,
    payload: ReadPresetPayload,
}

impl<'a, R: PresetReadRepo> PresetReadSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: ReadPresetPayload) -> Self {
        Self {
            repos,
            ctx,
            payload,
        }
    }
}

impl<R: PresetReadRepo> UsecaseAPI<ReadPresetResponse> for PresetReadSvc<'_, R> {
    async fn exec(&self) -> Result<ReadPresetResponse, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let preset = self
            .repos
            .preset()
            .get(&auth.username, &self.payload.0)
            .await?;
        Ok(ReadPresetResponse(preset))
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::preset::{Preset, PresetCategory, PresetId, PresetName};
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        prompt::base::Params,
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

    fn payload() -> ReadPresetPayload {
        ReadPresetPayload(id("zongli"))
    }

    #[tokio::test]
    async fn reads_the_asked_preset_of_the_logged_in_user() {
        let mut repo = MockPresetRepository::new();
        repo.expect_get()
            .withf(|owner, name| {
                owner.0 == "alice" && name.name.0 == "zongli" && name.category.0 == "characters"
            })
            .once()
            .returning(|_, name| {
                Ok(Preset {
                    id: name.clone(),
                    params: Params::new(),
                    loras: vec![],
                })
            });
        let read = PresetReadSvc::new(&Repos(repo), &alice(), payload())
            .exec()
            .await;
        assert_eq!(read.unwrap().0.id, id("zongli"));
    }

    #[tokio::test]
    async fn a_guest_reads_nothing() {
        let guest = Context::guest(trace_id());
        let result = PresetReadSvc::new(&Repos(MockPresetRepository::new()), &guest, payload())
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

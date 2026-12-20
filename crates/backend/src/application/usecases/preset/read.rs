use domain::{ctx::Context, errors::DomainError};
use dto::resources::presets::{ReadPresetPayload, ReadPresetResponse};
use pkg::trait_repos;

use crate::application::ports::{repository::container::HasPreset, usecase::UsecaseAPI};

trait_repos!(PresetReadRepo, HasPreset);

/// One of the logged-in user's presets. One that isn't there is `NotFound`; a guest is
/// `NotAllowed`.
pub struct PresetReadSvc<'a, R: PresetReadRepo> {
    #[allow(dead_code)] // skeleton: nothing reads the fields until exec is written
    repos: &'a R,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: ReadPresetPayload,
}

impl<'a, R: PresetReadRepo> PresetReadSvc<'a, R> {
    pub fn new(_repos: &'a R, _ctx: &'a Context, _payload: ReadPresetPayload) -> Self {
        todo!("presets: keep them")
    }
}

impl<R: PresetReadRepo> UsecaseAPI<ReadPresetResponse> for PresetReadSvc<'_, R> {
    async fn exec(&self) -> Result<ReadPresetResponse, DomainError> {
        todo!("presets: auth or NotAllowed, repo.get(&auth.username, &name)")
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::preset::{Preset, PresetName};
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        prompt::base::Params,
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

    fn payload() -> ReadPresetPayload {
        ReadPresetPayload(PresetName("zongli".into()))
    }

    #[tokio::test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    async fn reads_the_asked_preset_of_the_logged_in_user() {
        let mut repo = MockPresetRepository::new();
        repo.expect_get()
            .withf(|owner, name| owner.0 == "alice" && name.0 == "zongli")
            .once()
            .returning(|_, name| {
                Ok(Preset {
                    name: name.clone(),
                    params: Params::new(),
                    loras: vec![],
                })
            });
        let read = PresetReadSvc::new(&Repos(repo), &alice(), payload())
            .exec()
            .await;
        assert_eq!(read.unwrap().0.name.0, "zongli");
    }

    #[tokio::test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    async fn a_guest_reads_nothing() {
        let guest = Context::guest(trace_id());
        let result = PresetReadSvc::new(&Repos(MockPresetRepository::new()), &guest, payload())
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

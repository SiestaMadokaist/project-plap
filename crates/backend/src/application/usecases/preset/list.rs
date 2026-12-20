use domain::{ctx::Context, errors::DomainError};
use dto::resources::presets::ListPresetsResponse;
use pkg::trait_repos;

use crate::application::ports::{repository::container::HasPreset, usecase::UsecaseAPI};

trait_repos!(PresetListRepo, HasPreset);

/// The names of the logged-in user's presets, sorted by name (the repository sorts). A guest is
/// `NotAllowed`: the owner is the token's, never the request's.
pub struct PresetListSvc<'a, R: PresetListRepo> {
    #[allow(dead_code)] // skeleton: nothing reads the fields until exec is written
    repos: &'a R,
    #[allow(dead_code)]
    ctx: &'a Context,
}

impl<'a, R: PresetListRepo> PresetListSvc<'a, R> {
    pub fn new(_repos: &'a R, _ctx: &'a Context) -> Self {
        todo!("presets: keep them")
    }
}

impl<R: PresetListRepo> UsecaseAPI<ListPresetsResponse> for PresetListSvc<'_, R> {
    async fn exec(&self) -> Result<ListPresetsResponse, DomainError> {
        todo!("presets: auth or NotAllowed, repo.list(&auth.username)")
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

    #[tokio::test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    async fn lists_the_presets_of_the_logged_in_user() {
        let mut repo = MockPresetRepository::new();
        repo.expect_list()
            .withf(|owner| owner.0 == "alice")
            .once()
            .returning(|_| {
                Ok(vec![
                    PresetName("ayaka".into()),
                    PresetName("zongli".into()),
                ])
            });
        let listed = PresetListSvc::new(&Repos(repo), &alice()).exec().await;
        assert_eq!(listed.unwrap().presets.len(), 2);
    }

    #[tokio::test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    async fn a_guest_lists_nothing() {
        // a repository without expectations panics if asked
        let guest = Context::guest(trace_id());
        let result = PresetListSvc::new(&Repos(MockPresetRepository::new()), &guest)
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

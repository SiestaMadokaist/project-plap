use domain::{ctx::Context, errors::DomainError};
use dto::{resources::presets::WritePresetPayload, response::Placeholder};
use pkg::trait_repos;

use crate::application::ports::{
    repository::{container::HasPreset, preset::PresetRepository},
    usecase::UsecaseAPI,
};

trait_repos!(PresetWriteRepo, HasPreset);

/// Keeps the preset under the logged-in user, replacing the one of the same name. **A preset that
/// doesn't pass `Preset::validate` is refused** (`ValidationError`) before anything is written:
/// the wire type can carry what the rules don't allow. A guest is `NotAllowed`.
pub struct PresetWriteSvc<'a, R: PresetWriteRepo> {
    repos: &'a R,
    ctx: &'a Context,
    payload: WritePresetPayload,
}

impl<'a, R: PresetWriteRepo> PresetWriteSvc<'a, R> {
    pub fn new(repos: &'a R, ctx: &'a Context, payload: WritePresetPayload) -> Self {
        Self {
            repos,
            ctx,
            payload,
        }
    }
}

impl<R: PresetWriteRepo> UsecaseAPI<Placeholder> for PresetWriteSvc<'_, R> {
    async fn exec(&self) -> Result<Placeholder, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let preset = &self.payload.0;
        preset.validate()?;
        self.repos.preset().write(&auth.username, preset).await?;
        Ok(Placeholder(200))
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::preset::{
        LoraAction, LoraChange, Preset, PresetCategory, PresetId, PresetName,
    };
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

    fn preset(loras: Vec<LoraChange>) -> WritePresetPayload {
        WritePresetPayload(Preset {
            id: id("zongli"),
            params: Params::new(),
            loras,
        })
    }

    async fn write(repo: MockPresetRepository, p: WritePresetPayload) -> Result<(), DomainError> {
        PresetWriteSvc::new(&Repos(repo), &alice(), p)
            .exec()
            .await
            .map(|_| ())
    }

    #[tokio::test]
    async fn a_preset_is_kept_under_the_logged_in_user() {
        let mut repo = MockPresetRepository::new();
        repo.expect_write()
            .withf(|owner, preset| owner.0 == "alice" && preset.id == id("zongli"))
            .once()
            .returning(|_, preset| Ok(preset.clone()));
        write(repo, preset(vec![])).await.unwrap();
    }

    #[tokio::test]
    async fn a_preset_that_breaks_the_rules_is_not_written() {
        let twice = vec![
            LoraChange {
                name: "x.safetensors".into(),
                action: LoraAction::Add,
            },
            LoraChange {
                name: "x.safetensors".into(),
                action: LoraAction::Remove,
            },
        ];
        // a repository without expectations panics if written to
        let result = write(MockPresetRepository::new(), preset(twice)).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }
}

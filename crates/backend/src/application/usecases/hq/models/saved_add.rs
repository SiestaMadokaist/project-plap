use domain::{
    ctx::Context,
    errors::DomainError,
    saved_model::{family_of, is_family, SavedModelId},
};
use dto::resources::saved_models::{AddSavedModelPayload, AddSavedModelResponse};
use pkg::{trait_clients, trait_repos};

use crate::application::ports::{
    clients::{container::HasModelCatalog, model_catalog::ModelCatalog},
    repository::{
        container::{HasSavedModel, HasUser},
        saved_model::SavedModelRepository,
    },
    usecase::UsecaseAPI,
};

trait_repos!(AddSavedModelRepos, HasUser, HasSavedModel);
trait_clients!(AddSavedModelClients, HasModelCatalog);

/// `POST /hq/models/saved/add`: a creator. the vendor's catalog `describe`s it, then `put` under the
/// caller's username: a wrong id saves nothing.
/// Saving one again asks the vendor again and replaces it.
pub struct AddSavedModelSvc<'a, R: AddSavedModelRepos, C: AddSavedModelClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: AddSavedModelPayload,
}

impl<'a, R: AddSavedModelRepos, C: AddSavedModelClients> AddSavedModelSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: AddSavedModelPayload,
    ) -> Self {
        Self {
            repos,
            clients,
            ctx,
            payload,
        }
    }
}

impl<R: AddSavedModelRepos, C: AddSavedModelClients> UsecaseAPI<AddSavedModelResponse>
    for AddSavedModelSvc<'_, R, C>
{
    async fn exec(&self) -> Result<AddSavedModelResponse, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let wanted = self.payload.family.as_deref().filter(|f| !f.is_empty());
        if wanted.is_some_and(|f| !is_family(f)) {
            return Err(DomainError::ValidationError(
                "a family is lowercase letters, digits, '.', '_' and '-'".into(),
            ));
        }
        let mut model = match &self.payload.id {
            SavedModelId::Civitai { version } => {
                self.clients.model_catalog().describe(version).await?
            }
        };
        let key = model.id.sort_key();
        let kept = self.repos.saved_model().list(&auth.username).await?;
        // saving again must not undo a correction
        model.family = wanted
            .map(str::to_string)
            .or_else(|| {
                kept.into_iter()
                    .find(|m| m.id.sort_key() == key)
                    .and_then(|m| m.family)
            })
            .or_else(|| family_of(&model.base_model));
        self.repos.saved_model().put(&auth.username, &model).await?;
        Ok(AddSavedModelResponse { model })
    }
}

#[cfg(test)]
mod tests {
    use domain::saved_model::SavedModel;
    use pkg::{
        auth::claims::{AuthClaims, Username},
        civitai::typing::ModelCategory,
        id::{InferenceModelId, TraceFlag, TraceId},
        types::time::Timestamp,
    };

    use super::*;
    use crate::application::ports::{
        clients::model_catalog::MockModelCatalog,
        repository::{saved_model::MockSavedModelRepository, user::MockUserRepository},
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

    struct Clients(MockModelCatalog);
    impl HasModelCatalog for Clients {
        type Catalog = MockModelCatalog;
        fn model_catalog(&self) -> &Self::Catalog {
            &self.0
        }
    }

    fn repos(saved: MockSavedModelRepository) -> Repos {
        Repos(MockUserRepository::new(), saved)
    }

    fn alice() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(
            claims,
            TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4()),
        )
    }

    fn payload() -> AddSavedModelPayload {
        AddSavedModelPayload {
            id: SavedModelId::Civitai {
                version: InferenceModelId(12),
            },
            family: None,
        }
    }

    #[tokio::test]
    async fn what_the_catalog_describes_is_saved_for_the_caller() {
        let mut catalog = MockModelCatalog::new();
        catalog.expect_describe().times(1).returning(|version| {
            Ok(SavedModel {
                id: SavedModelId::Civitai { version: *version },
                name: "A - v1".into(),
                base_model: "Anima".into(),
                folder: ModelCategory::Loras,
                filename: Some("a.safetensors".into()),
                page: None,
                size: Some(1),
                family: None,
            })
        });
        let mut saved = MockSavedModelRepository::new();
        saved.expect_list().returning(|_| Ok(vec![]));
        saved
            .expect_put()
            .times(1)
            .withf(|owner, model| {
                owner.0 == "alice"
                    && model.id.sort_key() == "civitai#12"
                    && model.family.as_deref() == Some("anima")
            })
            .returning(|_, _| Ok(()));
        let (repos, clients, ctx) = (repos(saved), Clients(catalog), alice());
        let out = AddSavedModelSvc::new(&repos, &clients, &ctx, payload())
            .exec()
            .await
            .unwrap();
        assert_eq!(out.model.name, "A - v1");
    }

    #[tokio::test]
    async fn a_version_that_is_not_there_saves_nothing() {
        let mut catalog = MockModelCatalog::new();
        catalog
            .expect_describe()
            .returning(|_| Err(DomainError::NotFound));
        let (repos, clients, ctx) = (
            repos(MockSavedModelRepository::new()),
            Clients(catalog),
            alice(),
        );
        let out = AddSavedModelSvc::new(&repos, &clients, &ctx, payload())
            .exec()
            .await;
        assert!(matches!(out, Err(DomainError::NotFound)));
    }
}

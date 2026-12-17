use domain::{ctx::Context, errors::DomainError, storage::StoragePrefix};
use dto::resources::uploads::{UploadListPayload, UploadListResponse, UploadedFile};
use pkg::macros::trait_clients;

use crate::application::ports::{
    clients::{container::HasOutputStorage, storage::StorageClient},
    usecase::UsecaseAPI,
};

trait_clients!(ListClients, HasOutputStorage);

pub struct ListUploadsSvc<'a, C: ListClients> {
    clients: &'a C,
    ctx: &'a Context,
    payload: UploadListPayload,
}

impl<'a, C: ListClients> ListUploadsSvc<'a, C> {
    pub fn new(clients: &'a C, ctx: &'a Context, payload: UploadListPayload) -> Self {
        Self {
            clients,
            ctx,
            payload,
        }
    }

    /// `<username>/<date>/<medium>/`, the folder `PresignUploadSvc` stores that kind into. The
    /// username is the logged-in user's, so a user can only list their own uploads.
    fn prefix(&self) -> Result<StoragePrefix, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let date = self.payload.date.format("%Y-%m-%d");
        let medium = self.payload.medium.folder();
        Ok(StoragePrefix(format!("{}/{date}/{medium}/", auth.username)))
    }
}

/// the last segment of a path
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl<C: ListClients> UsecaseAPI<UploadListResponse> for ListUploadsSvc<'_, C> {
    async fn exec(&self) -> Result<UploadListResponse, DomainError> {
        let storage = self.clients.output_storage();
        // recursive: no separator, so everything under the folder comes back at once
        let tree = storage.ls(&self.prefix()?, true).await?;
        let mut paths: Vec<_> = tree
            .paths
            .into_iter()
            // a "folder" made by hand in the bucket console is an empty key ending in `/`
            .filter(|path| !path.0.ends_with('/'))
            .collect();
        // names start with their upload time, so this is oldest first
        paths.sort_by(|a, b| {
            file_name(&a.0)
                .cmp(file_name(&b.0))
                .then_with(|| a.0.cmp(&b.0))
        });
        let files = paths
            .into_iter()
            .map(|path| UploadedFile {
                url: storage.public_url(&path),
                path,
            })
            .collect();
        Ok(UploadListResponse { files })
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        storage::{DirTree, StoragePath},
        storyboard::inference::Medium,
    };
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::time::Timestamp,
    };

    use crate::application::ports::clients::storage::MockStorageClient;

    use super::*;

    struct Clients(MockStorageClient);

    impl HasOutputStorage for Clients {
        type OutputStorage = MockStorageClient;
        fn output_storage(&self) -> &Self::OutputStorage {
            &self.0
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn user(name: &str) -> Context {
        let claims = AuthClaims {
            username: Username(name.into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    fn payload() -> UploadListPayload {
        UploadListPayload {
            date: chrono::NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
            medium: Medium::Video,
        }
    }

    fn tree(paths: &[&str]) -> DirTree {
        DirTree {
            paths: paths.iter().map(|p| StoragePath(p.to_string())).collect(),
            prefixes: vec![],
        }
    }

    async fn exec(
        storage: MockStorageClient,
        ctx: &Context,
    ) -> Result<UploadListResponse, DomainError> {
        let clients = Clients(storage);
        ListUploadsSvc::new(&clients, ctx, payload()).exec().await
    }

    #[tokio::test]
    async fn lists_the_videos_of_the_day_oldest_first() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage
            .expect_ls()
            .withf(|prefix, recursive| prefix.0 == "alice/2026-11-30/video/" && *recursive)
            .once()
            .returning(|_, _| {
                Ok(tree(&[
                    "alice/2026-11-30/video/0000000000300-c.mp4",
                    "alice/2026-11-30/video/0000000000100-a.mp4",
                    "alice/2026-11-30/video/0000000000200-b.webm",
                    "alice/2026-11-30/video/",
                ]))
            });
        storage
            .expect_public_url()
            .returning(|path| format!("https://cdn/{path}"));

        let response = exec(storage, &user("alice")).await?;
        let listed: Vec<_> = response.files.iter().map(|f| f.path.0.as_str()).collect();
        assert_eq!(
            listed,
            vec![
                "alice/2026-11-30/video/0000000000100-a.mp4",
                "alice/2026-11-30/video/0000000000200-b.webm",
                "alice/2026-11-30/video/0000000000300-c.mp4",
            ]
        );
        assert_eq!(
            response.files[0].url,
            "https://cdn/alice/2026-11-30/video/0000000000100-a.mp4"
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_empty_day_is_an_empty_list() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage.expect_ls().returning(|_, _| Ok(tree(&[])));
        assert!(exec(storage, &user("alice")).await?.files.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn only_the_callers_folder_is_listed() -> Result<(), DomainError> {
        // whoever is logged in, that is the folder asked for: the request can't name another
        for name in ["alice", "bob"] {
            let mut storage = MockStorageClient::new();
            let expected = format!("{name}/2026-11-30/video/");
            storage
                .expect_ls()
                .withf(move |prefix, _| prefix.0 == expected)
                .once()
                .returning(|_, _| Ok(tree(&[])));
            exec(storage, &user(name)).await?;
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_guest_cannot_list() {
        // a storage without expectations panics if anything gets listed
        let guest = Context::guest(trace_id());
        let result = exec(MockStorageClient::new(), &guest).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn each_medium_is_its_own_folder() -> Result<(), DomainError> {
        for (medium, folder) in [(Medium::Image, "image"), (Medium::Video, "video")] {
            let mut storage = MockStorageClient::new();
            let expected = format!("alice/2026-11-30/{folder}/");
            storage
                .expect_ls()
                .withf(move |prefix, _| prefix.0 == expected)
                .once()
                .returning(|_, _| Ok(tree(&[])));
            let clients = Clients(storage);
            let payload = UploadListPayload {
                medium,
                ..payload()
            };
            ListUploadsSvc::new(&clients, &user("alice"), payload)
                .exec()
                .await?;
        }
        Ok(())
    }

    #[test]
    fn the_request_has_no_username_and_the_date_must_be_a_calendar_date() {
        let parse = |body: serde_json::Value| serde_json::from_value::<UploadListPayload>(body);
        let day = serde_json::json!({"date": "2026-11-30", "medium": "video"});
        assert!(parse(day).is_ok());
        // a username in the body is not part of the request: it is ignored, not obeyed
        let sent =
            parse(serde_json::json!({"username": "bob", "date": "2026-11-30", "medium": "image"}))
                .unwrap();
        assert_eq!(sent.date.to_string(), "2026-11-30");
        for bad in ["2026-13-01", "2026-11-31", "30-11-2026", "2026-11", "*", ""] {
            let body = serde_json::json!({"date": bad, "medium": "video"});
            assert!(parse(body).is_err(), "{bad:?}");
        }
        // which kind has to be asked for, and it is one of the two
        assert!(parse(serde_json::json!({"date": "2026-11-30"})).is_err());
        let audio = serde_json::json!({"date": "2026-11-30", "medium": "audio"});
        assert!(parse(audio).is_err());
    }
}

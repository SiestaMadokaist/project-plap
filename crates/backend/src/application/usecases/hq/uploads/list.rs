use domain::{errors::DomainError, storage::StoragePrefix};
use dto::resources::uploads::{UploadListPayload, UploadListResponse, UploadedFile};
use pkg::macros::trait_clients;

use crate::application::ports::{
    clients::{container::HasOutputStorage, storage::StorageClient},
    usecase::UsecaseAPI,
};

trait_clients!(ListClients, HasOutputStorage);

pub struct ListUploadsSvc<'a, C: ListClients> {
    clients: &'a C,
    payload: UploadListPayload,
}

impl<'a, C: ListClients> ListUploadsSvc<'a, C> {
    pub fn new(clients: &'a C, payload: UploadListPayload) -> Self {
        Self { clients, payload }
    }

    /// `<username>/<date>/`, the folder `PresignUploadSvc` stores into
    fn prefix(&self) -> Result<StoragePrefix, DomainError> {
        let username = &self.payload.username.0;
        // a `/` would let the name reach into other folders
        if username.is_empty() || username.contains('/') {
            return Err(DomainError::ValidationError(
                "username must not be empty or contain '/'".into(),
            ));
        }
        let date = self.payload.date.format("%Y-%m-%d");
        Ok(StoragePrefix(format!("{username}/{date}/")))
    }
}

/// the last segment of a path
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl<C: ListClients> UsecaseAPI<UploadListResponse> for ListUploadsSvc<'_, C> {
    async fn exec(&self) -> Result<UploadListResponse, DomainError> {
        let storage = self.clients.output_storage();
        // recursive: no separator, so every folder under the day comes back at once
        let tree = storage.ls(&self.prefix()?, true).await?;
        let mut paths: Vec<_> = tree
            .paths
            .into_iter()
            // a "folder" made by hand in the bucket console is an empty key ending in `/`
            .filter(|path| !path.0.ends_with('/'))
            .collect();
        // names start with their upload time, so this is oldest first across folders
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
    use domain::storage::{DirTree, StoragePath};
    use pkg::auth::claims::Username;

    use crate::application::ports::clients::storage::MockStorageClient;

    use super::*;

    struct Clients(MockStorageClient);

    impl HasOutputStorage for Clients {
        type OutputStorage = MockStorageClient;
        fn output_storage(&self) -> &Self::OutputStorage {
            &self.0
        }
    }

    fn payload(username: &str) -> UploadListPayload {
        UploadListPayload {
            username: Username(username.into()),
            date: chrono::NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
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
        username: &str,
    ) -> Result<UploadListResponse, DomainError> {
        let clients = Clients(storage);
        ListUploadsSvc::new(&clients, payload(username))
            .exec()
            .await
    }

    #[tokio::test]
    async fn lists_the_whole_day_oldest_first_across_folders() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage
            .expect_ls()
            .withf(|prefix, recursive| prefix.0 == "alice/2026-11-30/" && *recursive)
            .once()
            .returning(|_, _| {
                Ok(tree(&[
                    "alice/2026-11-30/output/0000000000300-c.png",
                    "alice/2026-11-30/video/0000000000100-a.mp4",
                    "alice/2026-11-30/output/0000000000200-b.png",
                    "alice/2026-11-30/video/",
                ]))
            });
        storage
            .expect_public_url()
            .returning(|path| format!("https://cdn/{path}"));

        let response = exec(storage, "alice").await?;
        let listed: Vec<_> = response.files.iter().map(|f| f.path.0.as_str()).collect();
        assert_eq!(
            listed,
            vec![
                "alice/2026-11-30/video/0000000000100-a.mp4",
                "alice/2026-11-30/output/0000000000200-b.png",
                "alice/2026-11-30/output/0000000000300-c.png",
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
        assert!(exec(storage, "alice").await?.files.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn a_username_that_could_leave_its_folder_is_rejected() {
        for username in ["", "alice/2026-11-30/output", "../bob", "a/b"] {
            // a mock without expectations panics if anything gets listed
            let result = exec(MockStorageClient::new(), username).await;
            assert!(
                matches!(result, Err(DomainError::ValidationError(_))),
                "{username:?}"
            );
        }
    }

    #[test]
    fn date_must_be_a_calendar_date() {
        let parse = |date: &str| {
            serde_json::from_value::<UploadListPayload>(
                serde_json::json!({"username": "alice", "date": date}),
            )
        };
        assert!(parse("2026-11-30").is_ok());
        for bad in ["2026-13-01", "2026-11-31", "30-11-2026", "2026-11", "*", ""] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}

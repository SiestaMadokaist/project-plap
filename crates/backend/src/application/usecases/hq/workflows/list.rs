use domain::{errors::DomainError, storage::StoragePath};
use dto::resources::workflows::{WorkflowListPayload, WorkflowListResponse};
use pkg::macros::trait_clients;

use super::{folder, is_workflow_of};
use crate::application::ports::{
    clients::{container::HasModelStorage, storage::StorageClient},
    usecase::UsecaseAPI,
};

trait_clients!(WorkflowListClients, HasModelStorage);

/// The workflow files of one kind, in the model storage.
pub struct WorkflowListSvc<'a, C: WorkflowListClients> {
    clients: &'a C,
    payload: WorkflowListPayload,
}

impl<'a, C: WorkflowListClients> WorkflowListSvc<'a, C> {
    pub fn new(clients: &'a C, payload: WorkflowListPayload) -> Self {
        Self { clients, payload }
    }
}

impl<C: WorkflowListClients> UsecaseAPI<WorkflowListResponse> for WorkflowListSvc<'_, C> {
    async fn exec(&self) -> Result<WorkflowListResponse, DomainError> {
        let folder = folder(self.payload.kind);
        // only the folder itself, not its subfolders. Paths come back from inside the storage's
        // root folder (`MODEL_ROOTDIR`), so they start with `folder`.
        let tree = self.clients.model_storage().ls(&folder, false).await?;
        let mut workflows: Vec<StoragePath> = tree
            .paths
            .into_iter()
            .filter(|path| is_workflow_of(self.payload.kind, path))
            .collect();
        workflows.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(WorkflowListResponse { workflows })
    }
}

#[cfg(test)]
mod tests {
    use domain::storage::DirTree;

    use dto::resources::workflows::WorkflowKind;

    use super::*;
    use crate::application::ports::clients::storage::MockStorageClient;

    struct Clients(MockStorageClient);

    impl HasModelStorage for Clients {
        type ModelStorage = MockStorageClient;
        fn model_storage(&self) -> &Self::ModelStorage {
            &self.0
        }
    }

    async fn list(kind: WorkflowKind, found: &'static [&'static str]) -> Vec<String> {
        let expected = folder(kind).0;
        let mut storage = MockStorageClient::new();
        storage
            .expect_ls()
            .withf(move |prefix, recursive| prefix.0 == expected && !*recursive)
            .once()
            .returning(move |_, _| {
                Ok(DirTree {
                    paths: found.iter().map(|p| StoragePath(p.to_string())).collect(),
                    prefixes: vec![],
                })
            });
        let payload = WorkflowListPayload { kind };
        let listed = WorkflowListSvc::new(&Clients(storage), payload)
            .exec()
            .await
            .unwrap();
        listed.workflows.into_iter().map(|p| p.0).collect()
    }

    #[tokio::test]
    async fn lists_the_json_files_of_the_kind_as_wf_paths() {
        let found = &[
            "workflows/t2i/b.json",
            "workflows/t2i/a.json",
            "workflows/t2i/notes.txt",
            "workflows/t2i/old",
            "workflows/t2i/",
        ];
        assert_eq!(
            list(WorkflowKind::T2i, found).await,
            vec!["workflows/t2i/a.json", "workflows/t2i/b.json"]
        );
    }

    #[tokio::test]
    async fn each_kind_has_its_own_folder() {
        let found = &["workflows/i2v/ltx.json"];
        assert_eq!(
            list(WorkflowKind::I2v, found).await,
            vec!["workflows/i2v/ltx.json"]
        );
    }

    #[tokio::test]
    async fn nothing_outside_the_folder_is_returned() {
        // whatever the storage gives back, only direct files of the folder pass
        let found = &[
            "workflows/i2v/ltx.json",
            "workflows/t2i/sub/deep.json",
            "comfyui/workflows/t2i/x.json",
        ];
        assert!(list(WorkflowKind::T2i, found).await.is_empty());
    }

    #[test]
    fn the_kind_is_read_as_t2i_or_i2v() {
        let kind =
            |s: &str| serde_json::from_value::<WorkflowListPayload>(serde_json::json!({"kind": s}));
        assert_eq!(kind("t2i").unwrap().kind, WorkflowKind::T2i);
        assert_eq!(kind("i2v").unwrap().kind, WorkflowKind::I2v);
        for bad in ["T2I", "video", "../x", ""] {
            assert!(kind(bad).is_err(), "{bad:?}");
        }
    }
}

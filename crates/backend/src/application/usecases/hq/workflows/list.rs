use domain::{errors::DomainError, storage::StoragePrefix, storyboard::workflow::WorkflowName};
use dto::resources::workflows::{WorkflowListPayload, WorkflowListResponse};
use pkg::macros::trait_clients;

use crate::application::ports::{
    clients::{container::HasModelStorage, storage::StorageClient},
    usecase::UsecaseAPI,
};

trait_clients!(WorkflowListClients, HasModelStorage);

/// The workflows of one kind: general, any task of that kind can use any of them.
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
        let kind = self.payload.kind;
        // paths come inside the storage's root folder (`MODEL_ROOTDIR`), as a task's are read
        let folder = StoragePrefix(WorkflowName::folder(kind));
        let tree = self.clients.model_storage().ls(&folder, false).await?;
        // whatever isn't a `.json` with a plain name directly in the folder is not a workflow
        let mut workflows: Vec<WorkflowName> = tree
            .paths
            .iter()
            .filter_map(|path| WorkflowName::from_path(kind, path))
            .collect();
        workflows.sort();
        Ok(WorkflowListResponse { workflows })
    }
}

#[cfg(test)]
mod tests {
    use domain::storage::{DirTree, StoragePath};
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
        let expected = WorkflowName::folder(kind);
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
        let listed = WorkflowListSvc::new(&Clients(storage), WorkflowListPayload { kind })
            .exec()
            .await
            .unwrap();
        listed.workflows.into_iter().map(|n| n.0).collect()
    }

    #[tokio::test]
    async fn lists_the_workflows_of_the_kind_by_name_sorted() {
        let found = &[
            "workflows/t2i/b.json",
            "workflows/t2i/a.json",
            "workflows/t2i/notes.txt",
            "workflows/t2i/old",
            "workflows/t2i/Bad Name.json",
            "workflows/t2i/",
        ];
        assert_eq!(list(WorkflowKind::T2i, found).await, vec!["a", "b"]);
    }

    #[tokio::test]
    async fn nothing_outside_the_folder_of_the_kind_is_listed() {
        // whatever the storage gives back, only direct files of the folder pass
        let found = &[
            "workflows/i2v/ltx.json",
            "workflows/t2i/sub/deep.json",
            "comfyui/workflows/t2i/x.json",
        ];
        assert!(list(WorkflowKind::T2i, found).await.is_empty());
        assert_eq!(list(WorkflowKind::I2v, found).await, vec!["ltx"]);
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

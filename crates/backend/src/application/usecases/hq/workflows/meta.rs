use domain::errors::DomainError;
use dto::resources::workflows::{WorkflowKind, WorkflowMetaPayload, WorkflowMetaResponse};
use pkg::macros::trait_clients;

use super::{is_workflow_of, parse_workflow};
use crate::application::ports::{
    clients::{container::HasModelStorage, storage::StorageClient},
    usecase::UsecaseAPI,
};

trait_clients!(WorkflowMetaClients, HasModelStorage);

/// The meta of one workflow: its label and the model slots a task has to pick for.
pub struct WorkflowMetaSvc<'a, C: WorkflowMetaClients> {
    clients: &'a C,
    payload: WorkflowMetaPayload,
}

impl<'a, C: WorkflowMetaClients> WorkflowMetaSvc<'a, C> {
    pub fn new(clients: &'a C, payload: WorkflowMetaPayload) -> Self {
        Self { clients, payload }
    }
}

impl<C: WorkflowMetaClients> UsecaseAPI<WorkflowMetaResponse> for WorkflowMetaSvc<'_, C> {
    async fn exec(&self) -> Result<WorkflowMetaResponse, DomainError> {
        let path = &self.payload.path;
        // only what `/workflows/list` would list: no other file of the storage is read
        let listed = [WorkflowKind::T2i, WorkflowKind::I2v]
            .into_iter()
            .any(|kind| is_workflow_of(kind, path));
        if !listed {
            return Err(DomainError::ValidationError(format!(
                "{path} is not a workflow"
            )));
        }
        let json = self.clients.model_storage().read(path).await?;
        Ok(WorkflowMetaResponse(parse_workflow(path, &json)?.meta))
    }
}

#[cfg(test)]
mod tests {
    use domain::storage::StoragePath;

    use super::*;
    use crate::application::ports::clients::storage::MockStorageClient;

    const LTX_SAMPLE: &str = include_str!(
        "../../../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-ltx.json"
    );

    struct Clients(MockStorageClient);

    impl HasModelStorage for Clients {
        type ModelStorage = MockStorageClient;
        fn model_storage(&self) -> &Self::ModelStorage {
            &self.0
        }
    }

    async fn meta(
        storage: MockStorageClient,
        path: &str,
    ) -> Result<WorkflowMetaResponse, DomainError> {
        let payload = WorkflowMetaPayload {
            path: StoragePath(path.into()),
        };
        WorkflowMetaSvc::new(&Clients(storage), payload)
            .exec()
            .await
    }

    #[tokio::test]
    async fn gives_the_label_and_slots_but_not_the_nodes() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage
            .expect_read()
            .withf(|path| path.0 == "workflows/i2v/ltx.json")
            .once()
            .returning(|_| Ok(LTX_SAMPLE.into()));
        let found = meta(storage, "workflows/i2v/ltx.json").await?;
        let wire = serde_json::to_value(&found)?;
        assert_eq!(wire["label"], "LTX 2.3 I2V");
        assert_eq!(wire["models"][0]["slot"], "video");
        assert_eq!(wire["models"][0]["loader"], "checkpoint");
        assert_eq!(wire["models"][0]["family"], "ltx");
        assert!(wire.get("nodes").is_none());
        Ok(())
    }

    #[tokio::test]
    async fn nothing_but_a_listed_workflow_is_read() {
        for path in [
            "users/secrets.json",
            "workflows/i2v/../../secrets.json",
            "workflows/t2i/sub/x.json",
            "workflows/t2i-anima.json",
            "workflows/i2v/ltx",
        ] {
            // a storage without expectations panics if read
            let result = meta(MockStorageClient::new(), path).await;
            assert!(
                matches!(result, Err(DomainError::ValidationError(_))),
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn a_file_without_meta_is_refused() {
        let mut storage = MockStorageClient::new();
        storage
            .expect_read()
            .returning(|_| Ok(r#"{"1": {"class_type": "KSampler", "inputs": {}}}"#.into()));
        let result = meta(storage, "workflows/t2i/old.json").await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }
}

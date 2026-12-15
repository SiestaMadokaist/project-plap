use domain::errors::DomainError;
use dto::resources::workflows::{WorkflowMetaPayload, WorkflowMetaResponse};
use pkg::macros::trait_clients;

use super::cache::HasWorkflowCache;
use crate::application::ports::{clients::container::HasModelStorage, usecase::UsecaseAPI};

trait_clients!(WorkflowMetaClients, HasModelStorage, HasWorkflowCache);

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
        // the path is built from the kind and the validated name: no other file can be read
        let path = self.payload.name.path(self.payload.kind);
        let cache = self.clients.workflow_cache();
        let workflow = cache.load(self.clients.model_storage(), &path).await?;
        Ok(WorkflowMetaResponse(workflow.meta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::{
        ports::clients::storage::MockStorageClient, usecases::hq::workflows::cache::WorkflowCache,
    };

    const LTX_SAMPLE: &str = include_str!(
        "../../../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-ltx.json"
    );

    struct Clients(MockStorageClient, WorkflowCache);

    impl HasWorkflowCache for Clients {
        fn workflow_cache(&self) -> &WorkflowCache {
            &self.1
        }
    }

    impl HasModelStorage for Clients {
        type ModelStorage = MockStorageClient;
        fn model_storage(&self) -> &Self::ModelStorage {
            &self.0
        }
    }

    async fn meta(
        storage: MockStorageClient,
        kind: &str,
        name: &str,
    ) -> Result<WorkflowMetaResponse, DomainError> {
        let payload = serde_json::from_value(serde_json::json!({"kind": kind, "name": name}))
            .map_err(|e| DomainError::ValidationError(e.to_string()))?;
        WorkflowMetaSvc::new(&Clients(storage, WorkflowCache::default()), payload)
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
        let found = meta(storage, "i2v", "ltx").await?;
        let wire = serde_json::to_value(&found)?;
        assert_eq!(wire["label"], "LTX 2.3 I2V");
        assert_eq!(wire["models"][0]["slot"], "video");
        assert_eq!(wire["models"][0]["loader"], "checkpoint");
        assert_eq!(wire["models"][0]["family"], "ltx");
        assert!(wire.get("nodes").is_none());
        Ok(())
    }

    #[tokio::test]
    async fn a_name_that_is_not_a_workflow_reads_nothing() {
        for (kind, name) in [
            ("t2i", ".."),
            ("t2i", "a/b"),
            ("i2v", "../x"),
            ("i2v", "x.json"),
            ("video", "x"),
            ("t2i", ""),
        ] {
            // a storage without expectations panics if read
            let result = meta(MockStorageClient::new(), kind, name).await;
            assert!(
                matches!(result, Err(DomainError::ValidationError(_))),
                "{kind}/{name}"
            );
        }
    }

    #[tokio::test]
    async fn a_file_without_meta_is_refused() {
        let mut storage = MockStorageClient::new();
        storage
            .expect_read()
            .returning(|_| Ok(r#"{"1": {"class_type": "KSampler", "inputs": {}}}"#.into()));
        let result = meta(storage, "t2i", "old").await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }
}

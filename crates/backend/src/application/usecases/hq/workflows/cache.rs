//! Workflows, memoized: each is read from the storage once per process.

use std::{collections::HashMap, sync::Mutex};

use domain::{errors::DomainError, storage::StoragePath};
use pkg::comfy::workflow::template::WorkflowFile;

use super::parse_workflow;
use crate::application::ports::clients::storage::StorageClient;

/// Kept until the process ends: a workflow edited in the storage is only seen after a restart
/// (or, on lambda, by a new instance). One that fails to read or parse is not kept.
#[derive(Debug, Default)]
pub struct WorkflowCache(Mutex<HashMap<StoragePath, WorkflowFile>>);

impl WorkflowCache {
    pub async fn load<S: StorageClient>(
        &self,
        storage: &S,
        path: &StoragePath,
    ) -> Result<WorkflowFile, DomainError> {
        // a poisoned lock still holds whole entries: nothing is left half written
        let cached = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(path)
            .cloned();
        if let Some(workflow) = cached {
            return Ok(workflow);
        }
        // not locked while reading: two first requests may both read, which is harmless
        let json = storage
            .read(path)
            .await
            .inspect_err(|_| tracing::error!("failed to read {path}"))?;
        let workflow = parse_workflow(path, &json)?;
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path.clone(), workflow.clone());
        Ok(workflow)
    }
}

pub trait HasWorkflowCache {
    fn workflow_cache(&self) -> &WorkflowCache;
}

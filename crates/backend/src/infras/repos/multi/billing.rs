use domain::{
    billing::{CostSnapshot, COST_FILE},
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
};

use crate::{
    application::ports::{clients::storage::StorageClient, repository::billing::BillingCache},
    infras::storage::s3::S3Storage,
};

/// The cache in S3: `<BILLING_ROOTDIR>/cost-ec2.json` of `BILLING_BUCKET` (its own storage,
/// built from the `BILLING_*` env: the bucket is in `us-east-1`).
pub struct S3BillingCache {
    storage: S3Storage,
}

impl S3BillingCache {
    pub fn new(storage: S3Storage) -> Self {
        Self { storage }
    }

    /// the file, below the storage's own root folder (`BILLING_ROOTDIR`)
    fn key() -> StoragePath {
        StoragePath(COST_FILE.to_string())
    }
}

impl BillingCache for S3BillingCache {
    async fn read(&self) -> Result<Option<CostSnapshot>, DomainError> {
        let path = Self::key();
        // `S3Storage::read` says every failure is a lost connection, a missing object too, so
        // whether it is there is asked first (listing by its exact key)
        let found = self
            .storage
            .ls(&StoragePrefix(path.0.clone()), false)
            .await?;
        if !found.paths.contains(&path) {
            return Ok(None);
        }
        // a file that is there and is not a snapshot is an error: it is not paid for again
        Ok(Some(serde_json::from_str(
            &self.storage.read(&path).await?,
        )?))
    }

    async fn write(&self, snapshot: &CostSnapshot) -> Result<(), DomainError> {
        self.storage
            .write(&Self::key(), &serde_json::to_vec(snapshot)?)
            .await
    }
}

use domain::{billing::CostSnapshot, errors::DomainError};

use crate::{
    application::ports::repository::billing::BillingCache, infras::storage::s3::S3Storage,
};

/// The cache in S3: `<BILLING_ROOTDIR>/cost-ec2.json` of `BILLING_BUCKET` (its own storage,
/// built from the `BILLING_*` env: the bucket is in `us-east-1`).
pub struct S3BillingCache {
    #[allow(dead_code)] // skeleton: nothing reads it until the impl is written
    storage: S3Storage,
}

impl S3BillingCache {
    pub fn new(_storage: S3Storage) -> Self {
        todo!("billing: keep the storage")
    }
}

impl BillingCache for S3BillingCache {
    async fn read(&self) -> Result<Option<CostSnapshot>, DomainError> {
        todo!("billing: is the file there (ls its exact key, as S3PresetRepository::get does), read, parse; absent is None")
    }

    async fn write(&self, _snapshot: &CostSnapshot) -> Result<(), DomainError> {
        todo!("billing: storage.write the json at COST_FILE")
    }
}

// #[cfg(feature = "datatransfer")]
use std::path::{Path, PathBuf};

use domain::{
    errors::DomainError,
    storage::{DirTree, ItemVersion, StorageBucket, StoragePath, StoragePrefix},
};

#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait StorageClient {
    fn provider_name() -> String;
    fn bucket(&self) -> StorageBucket;
    async fn read(&self, path: &StoragePath) -> Result<String, DomainError>;
    /// A short-lived presigned GET url, for handing a single object straight to the browser.
    async fn presigned_get(
        &self,
        path: &StoragePath,
        ttl: std::time::Duration,
    ) -> Result<String, DomainError>;
    /// A short-lived presigned PUT url, for the browser to upload a single object directly.
    /// The upload is rejected unless its body is exactly `size` bytes.
    async fn presigned_put(
        &self,
        path: &StoragePath,
        size: u64,
        ttl: std::time::Duration,
    ) -> Result<String, DomainError>;
    async fn write(&self, path: &StoragePath, data: &[u8]) -> Result<(), DomainError>;
    async fn delete(&self, path: &StoragePath) -> Result<(), DomainError>;
    fn public_url(&self, path: &StoragePath) -> String;
    async fn ls(&self, prefix: &StoragePrefix, recursive: bool) -> Result<DirTree, DomainError>;

    // #[cfg(feature = "datatransfer")]
    async fn upload(&self, local: &Path, remote: &StoragePath) -> Result<(), DomainError>;
    // #[cfg(feature = "datatransfer")]
    async fn download(&self, remote: &StoragePath, local: &Path) -> Result<(), DomainError>;

    // #[cfg(feature = "datatransfer")]
    fn abs_path(&self, path: &Path) -> PathBuf;

    async fn versions(&self, path: &StoragePath) -> Result<ItemVersion, DomainError>;
}

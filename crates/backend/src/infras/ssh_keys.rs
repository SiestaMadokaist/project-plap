//! `SshKeys` over a storage: `<WORKER_ROOTDIR>sshkey/<provider>`.

use domain::{
    commands::ssh::{SshPriv, SshProvider},
    errors::DomainError,
};

use crate::application::ports::clients::{ssh_keys::SshKeys, storage::StorageClient};

/// Reads the keys from a storage of their own: `WORKER_BUCKET`, `WORKER_REGION`, rooted at
/// `WORKER_ROOTDIR` (`worker/`), which is **not** under the model root, so no endpoint that
/// reads or presigns a model path can reach it. The api's role may only `GetObject` there
/// (`terraform/iam.tf`, `SshKeyRead`); the owner uploads the files with the aws cli.
#[derive(Debug)]
pub struct S3SshKeys<S> {
    #[allow(dead_code)] // skeleton: `key` reads it once implemented
    storage: S,
}

impl<S: StorageClient> S3SshKeys<S> {
    pub fn new(storage: S) -> Self {
        Self { storage }
    }
}

impl<S: StorageClient> SshKeys for S3SshKeys<S> {
    async fn key(&self, _provider: &SshProvider) -> Result<SshPriv, DomainError> {
        todo!("ssh: S3SshKeys::key: read sshkey/<provider> (NotFound if absent), refuse an empty file or a protected key")
    }
}

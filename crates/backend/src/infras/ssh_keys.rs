//! `SshKeys` over a storage: `<WORKER_ROOTDIR>sshkey/<provider>`.

use domain::{
    commands::ssh::{SshPriv, SshProvider},
    errors::DomainError,
    storage::StoragePath,
};
use russh::keys::decode_secret_key;

use crate::application::ports::clients::{ssh_keys::SshKeys, storage::StorageClient};

/// Reads the keys from a storage of their own: `WORKER_BUCKET`, `WORKER_REGION`, rooted at
/// `WORKER_ROOTDIR` (`worker/`), which is **not** under the model root, so no endpoint that
/// reads or presigns a model path can reach it. The api's role may only `GetObject` there
/// (`terraform/iam.tf`, `SshKeyRead`); the owner uploads the files with the aws cli.
#[derive(Debug)]
pub struct S3SshKeys<S> {
    storage: S,
}

impl<S: StorageClient> S3SshKeys<S> {
    pub fn new(storage: S) -> Self {
        Self { storage }
    }
}

impl<S: StorageClient> SshKeys for S3SshKeys<S> {
    async fn key(&self, provider: &SshProvider) -> Result<SshPriv, DomainError> {
        let path = StoragePath(format!("sshkey/{provider}"));
        let text = self.storage.read(&path).await?;
        // refused here, so the machine is never connected to with a key that can't be used. The
        // parser's error is dropped: nothing about the file goes further.
        if decode_secret_key(&text, None).is_err() {
            return Err(DomainError::ValidationError(format!(
                "the ssh key of {provider} is not a private key without a passphrase"
            )));
        }
        Ok(SshPriv(text))
    }
}

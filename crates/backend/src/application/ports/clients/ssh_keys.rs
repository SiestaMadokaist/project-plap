use domain::{
    commands::ssh::{SshPriv, SshProvider},
    errors::DomainError,
};

/// The private keys the api logs in to machines with, one per provider. Read-only: the owner
/// puts a key there by hand, and the api never writes, lists or deletes one. Narrow on purpose:
/// it is not a storage client, so no path can be asked for.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait SshKeys {
    /// The key kept for `provider`. `NotFound` when there is none (the caller says which
    /// provider, and where it goes). Read again on every call: a key is used once per init, and
    /// a new one is picked up without a deploy. **Never logged, never returned to a caller.**
    async fn key(&self, provider: &SshProvider) -> Result<SshPriv, DomainError>;
}

use domain::{ctx::Context, errors::DomainError};
use dto::resources::ssh::{RenewSshPayload, RenewSshResponse};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::container::{HasRemoteShell, HasSshKeys, HasWorkerTokenIssuer},
    repository::container::{HasUser, HasWorker},
    usecase::UsecaseAPI,
};

trait_repos!(RenewSshRepos, HasUser, HasWorker);
trait_clients!(
    RenewSshClients,
    HasSshKeys,
    HasRemoteShell,
    HasWorkerTokenIssuer
);

/// `POST /hq/compute/ssh/renew`: as `RenewDashSvc`, for a machine rented by hand: the login comes
/// from the request and the slots are `Platform::Ssh`'s.
///
/// 1. The owner only, `is_plain_instance_id`, and `SshTarget::assert_public` before the login is
///    looked at.
/// 2. The login, as init's (`ssh_keys().key(provider)` for a key).
/// 3. `held_slot(.., Ssh, instance)`. `None` is `Prerequisite` (init it).
/// 4. `remote_shell().run_as(target, "true", &[])`, before anything is written.
/// 5. `worker().renew_generation(..)`, the token, and `run_as(target, renew_command(), the token)`.
///
/// Failure policy and limits are `RenewDashSvc`'s. A slot whose lifetime ran out but that is
/// still held is renewed. The password, key and token are never logged or returned.
pub struct RenewSshSvc<'a, R: RenewSshRepos, C: RenewSshClients> {
    // skeleton: nothing reads them until `exec` is written
    #[allow(dead_code)]
    repos: &'a R,
    #[allow(dead_code)]
    clients: &'a C,
    #[allow(dead_code)]
    ctx: &'a Context,
    #[allow(dead_code)]
    payload: RenewSshPayload,
    #[allow(dead_code)]
    now: Timestamp,
}

impl<'a, R: RenewSshRepos, C: RenewSshClients> RenewSshSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: RenewSshPayload,
        now: Timestamp,
    ) -> Self {
        Self {
            repos,
            clients,
            ctx,
            payload,
            now,
        }
    }
}

impl<R: RenewSshRepos, C: RenewSshClients> UsecaseAPI<RenewSshResponse> for RenewSshSvc<'_, R, C> {
    async fn exec(&self) -> Result<RenewSshResponse, DomainError> {
        todo!("renew: ssh, the steps on RenewSshSvc")
    }
}

use domain::{
    commands::dash::{DashInstance, DashInstanceId, DashSpawn, DashSshEndpoint},
    errors::DomainError,
};

/// dash, as the api sees it. Dash's API is only partly known: the ssh endpoint is, the rest is
/// what the reaper and a spawn need of it. Its types are dash's own (`DashSpawn`, not
/// `SpawnRequest`, which is EC2-shaped).
///
/// Dash takes no startup script and no custom image, and a machine takes 2 to 3 minutes to be
/// reachable, so a spawn is not one call: `spawn` only creates the machine, and what makes it a
/// worker (its token, the setup script) is pushed over ssh once `ssh_endpoint` says it is
/// reachable. That second part is not designed here yet: the direction is a Step Functions
/// workflow (check, wait, push, activate or roll back), see `todos/feats/workers-are-slots.md`.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait DashClient {
    /// Creates a machine, not yet reachable, and gives it back as dash sees it. It does not wait
    /// for it to boot. Calling it is paying: whoever does must be able to end it, or the reaper
    /// will (it is listed by `list`, and an orphan if dash lost the `owner`).
    async fn spawn(&self, spawn: &DashSpawn) -> Result<DashInstance, DomainError>;
    /// the instances that are running
    async fn list(&self) -> Result<Vec<DashInstance>, DomainError>;
    /// How to ssh into one machine, fresh from dash each time: it is per machine and carries a
    /// password, which is a secret (see `DashSshEndpoint`). A machine that is still booting is
    /// `Ok` with `is_reachable() == false`, not an error; an instance dash doesn't know is an
    /// error.
    async fn ssh_endpoint(&self, id: &DashInstanceId) -> Result<DashSshEndpoint, DomainError>;
    /// for good; an instance already gone is `Ok`
    async fn terminate(&self, id: &DashInstanceId) -> Result<(), DomainError>;
}

use domain::{
    commands::dash::{DashInstance, DashInstanceId, DashSshEndpoint},
    errors::DomainError,
};

/// dash, as the api sees it: what is known of its api. Creating and ending a machine are not
/// here, and it takes no startup script, so a machine is made a worker over ssh
/// (`InitWorkerSvc`) once `ssh_endpoint` says it is reachable.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait DashClient {
    /// the instances that are running
    async fn list(&self) -> Result<Vec<DashInstance>, DomainError>;
    /// How to ssh into one machine, fresh from dash each time: it is per machine and carries a
    /// password, which is a secret (see `DashSshEndpoint`). A machine that is still booting is
    /// `Ok` with `is_reachable() == false`, not an error; an instance dash doesn't know is an
    /// error.
    async fn ssh_endpoint(&self, id: &DashInstanceId) -> Result<DashSshEndpoint, DomainError>;
}

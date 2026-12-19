use std::net::{IpAddr, Ipv4Addr};

use domain::{
    commands::compute::{ComputeInstance, ComputeInstanceID, SpawnRequest},
    errors::DomainError,
};

/// The control plane of the GPU instances (plap-ec2): what the api asks of it, as itself.
///
/// The instances are the ones it launched, and what it lists is what to act on: an id it doesn't
/// know is a `ValidationError`.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait ComputeClient {
    /// ours that aren't gone
    async fn list(&self) -> Result<Vec<ComputeInstance>, DomainError>;
    /// Every instance in the region that is not terminated, **whether the control plane launched
    /// it or not**: the ones it didn't have no `owner`. For the reaper, which must never see less
    /// than what bills: a machine nobody tagged is not one to forget, it is a stray, and is told
    /// about (never ended: the control plane only ends what it launched, see `ours`).
    async fn list_all(&self) -> Result<Vec<ComputeInstance>, DomainError>;
    async fn status(&self, id: &ComputeInstanceID) -> Result<ComputeInstance, DomainError>;
    /// launches one; it is `pending` when this answers
    async fn spawn(&self, request: &SpawnRequest) -> Result<ComputeInstance, DomainError>;
    /// `ip`, if there is one, is whitelisted first. Not for a spot instance.
    async fn start(
        &self,
        id: &ComputeInstanceID,
        ip: Option<IpAddr>,
    ) -> Result<ComputeInstance, DomainError>;
    /// not for a spot instance
    async fn stop(&self, id: &ComputeInstanceID) -> Result<ComputeInstance, DomainError>;
    async fn reboot(&self, id: &ComputeInstanceID) -> Result<ComputeInstance, DomainError>;
    /// for good: how a spot instance goes
    async fn terminate(&self, id: &ComputeInstanceID) -> Result<ComputeInstance, DomainError>;
    /// makes `ip` the one address the instances' security group lets in
    async fn whitelist(&self, ip: IpAddr) -> Result<(), DomainError>;
    /// points the engine's name at `ip`, which has to be one of our instances'
    async fn dns_set(&self, ip: Ipv4Addr) -> Result<(), DomainError>;
    /// takes the engine's name away, if it still points at `ip`; whether it did
    async fn dns_clear(&self, ip: Ipv4Addr) -> Result<bool, DomainError>;
}

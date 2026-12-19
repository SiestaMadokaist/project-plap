use domain::{
    errors::DomainError,
    worker::{ActiveWorker, Platform, WorkerInstanceId},
};

/// What the reaper asks of a platform: what is active, and to end one. Narrow on purpose: the
/// reaper can't stop, reboot or start anything. One impl per platform, over that platform's own
/// client (`infras::platforms`); a platform's words don't pass this port.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait WorkerPlatform {
    fn platform(&self) -> Platform;

    /// Everything that is billing, as the platform decides it (its adapter knows its own words).
    /// The same rule for all of them, on purpose: anything but terminated, a stopped one included
    /// (a stopped machine still bills its disk, and keeps its slot, spot or not), so the reaper
    /// ends it when its lifetime is up. Each says whether it is paused (stopped), and nothing of
    /// when it started: the age of a machine is its slot's `spawned_at`, ours.
    ///
    /// *Complete or an error*: the caller frees the slot of any machine this leaves out, so a
    /// list that is cut short (a page, a timeout) must fail and not return what it has.
    async fn active(&self) -> Result<Vec<ActiveWorker>, DomainError>;

    /// For good. Idempotent: a machine that is already gone is `Ok`.
    async fn terminate(&self, id: &WorkerInstanceId) -> Result<(), DomainError>;
}

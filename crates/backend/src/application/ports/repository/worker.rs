use domain::{
    commands::ssh::SshProvider,
    worker::{Engine, Worker, WorkerId, WorkerInstanceId, WorkerStatus},
};
use pkg::types::{time::Timestamp, unit::Generation};

use crate::application::ports::repository::error::RepositoryError;

pub type WorkerError = RepositoryError<WorkerId>;

/// The workers' own table: the slots, the rules a worker's machine is held to, and the last time
/// it was seen at work. A worker is not a user, and nothing here reads the users table.
///
/// The rows are made by hand and are never created or deleted here: how many there are is how
/// many machines can run at once.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait WorkerRepository {
    async fn get(&self, id: &WorkerId) -> Result<Worker, WorkerError>;

    /// every slot, in any status, sorted by id; a handful of rows
    async fn list(&self) -> Result<Vec<Worker>, WorkerError>;

    /// Takes one free slot of `engine` for a spawn, atomically: `Terminated` becomes `Starting`,
    /// `generation` becomes `next()`, `status_since`, `spawned_at` and `last_activity` are `now`,
    /// and no machine is recorded on it. Of the free ones it tries each in turn, from a random
    /// one, and two claims at once never get the same slot. Not for `Local`.
    ///
    /// `Conflict` when there is no free slot: the limit of what can run at once is reached.
    async fn claim(&self, engine: Engine, now: Timestamp) -> Result<Worker, WorkerError>;

    /// Takes **this** slot, as `claim` takes one, and records `vendor` and `instance` on it: the
    /// machine it is set up on. The write is conditional on the status and the generation read,
    /// so of two claims one wins.
    ///
    /// `NotFound` if there is no such worker; `Conflict` if it is not free.
    async fn claim_slot(
        &self,
        id: &WorkerId,
        vendor: &SshProvider,
        instance: &WorkerInstanceId,
        now: Timestamp,
    ) -> Result<Worker, WorkerError>;

    /// Moves a slot from `from` to `to` (`status_since` is `at`), only if it is still at
    /// `generation` and `from`. `false` when it is not: somebody else got there first, which is
    /// no error and is left alone. This is how a spawn says its launch was accepted
    /// (`Starting` to `Active`), or failed (to `Terminated`), and how the reaper sets a slot right.
    async fn transition(
        &self,
        id: &WorkerId,
        generation: Generation,
        from: WorkerStatus,
        to: WorkerStatus,
        at: Timestamp,
    ) -> Result<bool, WorkerError>;

    /// Sets `last_activity` and nothing else, so it can't overwrite another write to the record.
    /// Idempotent. `NotFound` if there is no such worker.
    async fn touch_activity(&self, id: &WorkerId, at: Timestamp) -> Result<(), WorkerError>;

    /// Starts a held slot again: `generation` becomes `next()`, `spawned_at` and
    /// `last_activity` are `now`, only if the slot is still at `generation` and is `Starting` or
    /// `Active`. `status`, `status_since` and `instance_id` are not touched. **Every token
    /// already out is refused from this write on**, so the machine has none that works until it
    /// is given one for the new generation. Gives the row as written; `None` when the slot was
    /// freed or claimed again since it was read, and nothing is written.
    async fn renew_generation(
        &self,
        id: &WorkerId,
        generation: Generation,
        now: Timestamp,
    ) -> Result<Option<Worker>, WorkerError>;
}

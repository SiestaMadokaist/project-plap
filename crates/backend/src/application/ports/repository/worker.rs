use domain::worker::{Platform, Worker, WorkerId, WorkerInstanceId, WorkerStatus};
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

    /// Every slot of `platform`, in any status. The table is a handful of rows, so it is a read of
    /// all of them; a spawn picks among them, and the reaper sets them right.
    async fn list_by_platform(&self, platform: Platform) -> Result<Vec<Worker>, WorkerError>;

    /// Takes one free slot of `platform` for a spawn, atomically: `Terminated` becomes `Starting`,
    /// `generation` becomes `next()`, `status_since`, `spawned_at` and `last_activity` are `now`. Of the free ones
    /// it tries each in turn, from a random one, and two claims at once never get the same slot
    /// (the write is conditional on the status and the generation it read). Not for `Local`.
    ///
    /// `Conflict` when there is no free slot: the limit of what can run at once is reached.
    async fn claim(&self, platform: Platform, now: Timestamp) -> Result<Worker, WorkerError>;

    /// Takes **this** slot, as `claim` takes one: `Terminated` becomes `Starting`, `generation`
    /// becomes `next()`, and `status_since`, `spawned_at` and `last_activity` are `now`; and
    /// records `instance` on it (`instance_id`), the machine it is set up on. For a
    /// ticket, which names its slot (a spawn does not: it takes whichever is free). Two calls for
    /// one slot meet on one row: the write is conditional on the status and the generation it read,
    /// so only one of them wins.
    ///
    /// `NotFound` if there is no such worker; `Conflict` if it is not free (held already, or
    /// `Local`), including when somebody claimed it between the read and the write. Not for `Local`.
    async fn claim_slot(
        &self,
        id: &WorkerId,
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

    /// Starts a held slot's lifetime again: `spawned_at` becomes `now`, and `last_activity` too
    /// (so the idle clock starts again as well), only if the slot is still at `generation` and
    /// is `Starting` or `Active`. `status`, `generation` and `instance_id` are not touched, so
    /// the tokens already out stay good and the new one is for the same generation. `false`
    /// when it is not (freed, or claimed again, since it was read): no error, and nothing is
    /// written. This is what a second init of the same ssh machine does, so that the owner can
    /// carry on after a lifetime ended without editing the table.
    async fn renew(
        &self,
        id: &WorkerId,
        generation: Generation,
        now: Timestamp,
    ) -> Result<bool, WorkerError>;

    /// `renew`, and a new generation: `generation` becomes `next()`, `spawned_at` and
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

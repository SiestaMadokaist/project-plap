use aws_sdk_dynamodb::Client;
use domain::worker::{Platform, Worker, WorkerId, WorkerStatus};
use pkg::types::{time::Timestamp, unit::Generation};

use crate::application::ports::repository::worker::{WorkerError, WorkerRepository};

/// The workers table (`{stage}-workers`, partition key `id`, a GSI `platform`), as a `WorkerItem`
/// kept like `UserItem` is: times in milliseconds, absent for `None`.
///
/// Every write is conditional, so no two of them can undo each other:
/// - `claim`: Query the GSI for `platform`, then for each free row in a random order an
///   `UpdateItem` with `status = :terminated AND generation = :read`, setting `Starting`,
///   `generation.next()`, `statusSince`, `spawnedAt` and `lastActivity`. `ConditionalCheckFailed` is the next one;
///   none left is `Conflict`.
/// - `transition`: `UpdateItem` with `generation = :g AND status = :from`; `ConditionalCheckFailed`
///   is `Ok(false)`.
/// - `touch_activity`: `UpdateItem` of `lastActivity` alone with `attribute_exists(id)`.
pub struct DDBWorkerRepository {
    #[allow(dead_code)] // skeleton: nothing reads them until the impl is written
    client: Client,
    #[allow(dead_code)]
    table: String,
}

impl DDBWorkerRepository {
    pub fn new(_client: Client, _table: String) -> Self {
        todo!("worker: keep the client and the table name")
    }
}

impl WorkerRepository for DDBWorkerRepository {
    async fn get(&self, _id: &WorkerId) -> Result<Worker, WorkerError> {
        todo!("worker: GetItem by id; NotFound when absent")
    }

    async fn list_by_platform(&self, _platform: Platform) -> Result<Vec<Worker>, WorkerError> {
        todo!("worker: Query the platform GSI, all pages")
    }

    async fn claim(&self, _platform: Platform, _now: Timestamp) -> Result<Worker, WorkerError> {
        todo!("worker: see the type's doc; Conflict when no slot is free")
    }

    async fn transition(
        &self,
        _id: &WorkerId,
        _generation: Generation,
        _from: WorkerStatus,
        _to: WorkerStatus,
        _at: Timestamp,
    ) -> Result<bool, WorkerError> {
        todo!("worker: conditional UpdateItem; a failed condition is Ok(false)")
    }

    async fn touch_activity(&self, _id: &WorkerId, _at: Timestamp) -> Result<(), WorkerError> {
        todo!("worker: UpdateItem lastActivity only, condition attribute_exists(id)")
    }
}

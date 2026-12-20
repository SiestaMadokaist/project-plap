use std::collections::HashMap;

use aws_sdk_dynamodb::{
    error::SdkError,
    operation::update_item::UpdateItemError,
    types::{AttributeValue, ReturnValue},
    Client,
};
use domain::worker::{Platform, Worker, WorkerId, WorkerStatus};
use pkg::types::{
    time::{Second, Timestamp},
    unit::Generation,
};

use crate::application::ports::repository::{
    error::RepositoryError,
    worker::{WorkerError, WorkerRepository},
};

/// GSI whose partition key is the `platform` attribute.
const PLATFORM_INDEX: &str = "platform";

type Item = HashMap<String, AttributeValue>;

/// domain keeps wall-clock seconds; the DynamoDB record stores milliseconds.
fn to_ms(ts: Timestamp) -> String {
    (ts.0 * 1_000).to_string()
}

fn serialize<E: ToString>(e: E) -> WorkerError {
    RepositoryError::Serialize(e.to_string())
}

fn text(item: &Item, name: &str) -> Result<String, WorkerError> {
    match item.get(name) {
        Some(AttributeValue::S(s)) => Ok(s.clone()),
        _ => Err(serialize(format!("{name} is missing or not a string"))),
    }
}

fn number(item: &Item, name: &str) -> Result<Option<i64>, WorkerError> {
    match item.get(name) {
        None | Some(AttributeValue::Null(_)) => Ok(None),
        Some(AttributeValue::N(n)) => n.parse().map(Some).map_err(serialize),
        _ => Err(serialize(format!("{name} is not a number"))),
    }
}

fn required(item: &Item, name: &str) -> Result<i64, WorkerError> {
    number(item, name)?.ok_or_else(|| serialize(format!("{name} is missing")))
}

/// an enum that is a lowercase word on the wire
fn word<T: serde::de::DeserializeOwned>(item: &Item, name: &str) -> Result<T, WorkerError> {
    serde_json::from_value(serde_json::Value::String(text(item, name)?)).map_err(serialize)
}

fn secs(item: &Item, name: &str) -> Result<Option<Second>, WorkerError> {
    Ok(number(item, name)?.map(Second))
}

fn at(item: &Item, name: &str) -> Result<Option<Timestamp>, WorkerError> {
    Ok(number(item, name)?.map(|ms| Timestamp(ms / 1_000)))
}

fn worker_of(item: &Item) -> Result<Worker, WorkerError> {
    Ok(Worker {
        id: WorkerId(text(item, "id")?),
        platform: word(item, "platform")?,
        status: word(item, "status")?,
        // a slot made by hand with no generation starts at the default, 0
        generation: Generation(number(item, "generation")?.unwrap_or(0) as u64),
        status_since: Timestamp(required(item, "statusSince")? / 1_000),
        spawned_at: Timestamp(required(item, "spawnedAt")? / 1_000),
        attribution_ttl: secs(item, "attributionTtl")?,
        maximum_lifetime: secs(item, "maximumLifetime")?,
        inactivity_tolerance: secs(item, "inactivityTolerance")?,
        last_activity: at(item, "lastActivity")?,
    })
}

fn n(value: impl ToString) -> AttributeValue {
    AttributeValue::N(value.to_string())
}

fn s(value: impl ToString) -> AttributeValue {
    AttributeValue::S(value.to_string())
}

/// a random order, without a dependency for it
fn shuffle<T>(items: &mut [T]) {
    for i in (1..items.len()).rev() {
        let j = getrandom::u64().unwrap_or(i as u64) as usize % (i + 1);
        items.swap(i, j);
    }
}

fn is_condition_failed(e: &SdkError<UpdateItemError>) -> bool {
    e.as_service_error()
        .is_some_and(|se| se.is_conditional_check_failed_exception())
}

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
    client: Client,
    table: String,
}

impl DDBWorkerRepository {
    pub fn new(client: Client, table: String) -> Self {
        Self { client, table }
    }
}

impl WorkerRepository for DDBWorkerRepository {
    async fn get(&self, id: &WorkerId) -> Result<Worker, WorkerError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .key("id", s(&id.0))
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(e.to_string()))?;
        let item = out
            .item
            .ok_or_else(|| RepositoryError::NotFound(id.clone()))?;
        worker_of(&item)
    }

    async fn list_by_platform(&self, platform: Platform) -> Result<Vec<Worker>, WorkerError> {
        let mut workers = Vec::new();
        let mut start = None;
        loop {
            let out = self
                .client
                .query()
                .table_name(&self.table)
                .index_name(PLATFORM_INDEX)
                .key_condition_expression("#platform = :platform")
                .expression_attribute_names("#platform", "platform")
                .expression_attribute_values(":platform", s(platform))
                .set_exclusive_start_key(start)
                .send()
                .await
                .map_err(|e| RepositoryError::Disconnected(e.to_string()))?;
            for item in out.items.unwrap_or_default() {
                workers.push(worker_of(&item)?);
            }
            // all pages: a list that is cut short would read as slots that don't exist
            match out.last_evaluated_key {
                Some(key) if !key.is_empty() => start = Some(key),
                _ => return Ok(workers),
            }
        }
    }

    async fn claim_slot(&self, _id: &WorkerId, _now: Timestamp) -> Result<Worker, WorkerError> {
        todo!("workers: get the row, refuse it unless is_free (Conflict), then claim's conditional UpdateItem on this id; ConditionalCheckFailed is Conflict")
    }

    async fn claim(&self, platform: Platform, now: Timestamp) -> Result<Worker, WorkerError> {
        let mut free: Vec<Worker> = self
            .list_by_platform(platform)
            .await?
            .into_iter()
            .filter(Worker::is_free)
            .collect();
        shuffle(&mut free);

        for slot in free {
            let claimed = self
                .client
                .update_item()
                .table_name(&self.table)
                .key("id", s(&slot.id.0))
                .condition_expression("#status = :terminated AND #generation = :read")
                .update_expression(
                    "SET #status = :starting, #generation = :next, statusSince = :now, \
                     spawnedAt = :now, lastActivity = :now",
                )
                .expression_attribute_names("#status", "status")
                .expression_attribute_names("#generation", "generation")
                .expression_attribute_values(":terminated", s(WorkerStatus::Terminated))
                .expression_attribute_values(":starting", s(WorkerStatus::Starting))
                .expression_attribute_values(":read", n(slot.generation.0))
                .expression_attribute_values(":next", n(slot.generation.next().0))
                .expression_attribute_values(":now", n(to_ms(now)))
                .return_values(ReturnValue::AllNew)
                .send()
                .await;
            match claimed {
                Ok(out) => {
                    let item = out
                        .attributes
                        .ok_or_else(|| serialize("update returned no attributes"))?;
                    return worker_of(&item);
                }
                // somebody took this one first: the next
                Err(e) if is_condition_failed(&e) => continue,
                Err(e) => return Err(RepositoryError::Disconnected(e.to_string())),
            }
        }
        Err(RepositoryError::Conflict(format!(
            "no free {platform} slot: the limit of what can run at once is reached"
        )))
    }

    async fn transition(
        &self,
        id: &WorkerId,
        generation: Generation,
        from: WorkerStatus,
        to: WorkerStatus,
        at: Timestamp,
    ) -> Result<bool, WorkerError> {
        let result = self
            .client
            .update_item()
            .table_name(&self.table)
            .key("id", s(&id.0))
            .condition_expression("#generation = :generation AND #status = :from")
            .update_expression("SET #status = :to, statusSince = :at")
            .expression_attribute_names("#status", "status")
            .expression_attribute_names("#generation", "generation")
            .expression_attribute_values(":generation", n(generation.0))
            .expression_attribute_values(":from", s(from))
            .expression_attribute_values(":to", s(to))
            .expression_attribute_values(":at", n(to_ms(at)))
            .send()
            .await;
        match result {
            Ok(_) => Ok(true),
            Err(e) if is_condition_failed(&e) => Ok(false),
            Err(e) => Err(RepositoryError::Disconnected(e.to_string())),
        }
    }

    async fn touch_activity(&self, id: &WorkerId, at: Timestamp) -> Result<(), WorkerError> {
        let result = self
            .client
            .update_item()
            .table_name(&self.table)
            .key("id", s(&id.0))
            .condition_expression("attribute_exists(id)")
            .update_expression("SET lastActivity = :at")
            .expression_attribute_values(":at", n(to_ms(at)))
            .send()
            .await;
        match result {
            Ok(_) => Ok(()),
            Err(e) if is_condition_failed(&e) => Err(RepositoryError::NotFound(id.clone())),
            Err(e) => Err(RepositoryError::Disconnected(e.to_string())),
        }
    }
}

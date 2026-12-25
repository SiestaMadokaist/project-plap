use crate::infras::aws_error::aws_error;
use std::collections::HashMap;

use aws_sdk_dynamodb::{
    error::{ProvideErrorMetadata, SdkError},
    operation::update_item::UpdateItemError,
    types::{AttributeValue, ReturnValue},
    Client,
};
use domain::{
    commands::ssh::SshProvider,
    worker::{Engine, Worker, WorkerId, WorkerInstanceId, WorkerStatus},
};
use pkg::types::{
    time::{Second, Timestamp},
    unit::Generation,
};

use crate::application::ports::repository::{
    error::RepositoryError,
    worker::{WorkerError, WorkerRepository},
};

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

fn disconnected(e: impl std::error::Error + ProvideErrorMetadata) -> WorkerError {
    RepositoryError::Disconnected(aws_error(e))
}

/// a string that may be absent
fn optional(item: &Item, name: &str) -> Result<Option<String>, WorkerError> {
    item.get(name).map(|_| text(item, name)).transpose()
}

fn worker_of(item: &Item) -> Result<Worker, WorkerError> {
    Ok(Worker {
        id: WorkerId(text(item, "id")?),
        engine: word(item, "engine")?,
        status: word(item, "status")?,
        generation: Generation(number(item, "generation")?.unwrap_or(0) as u64),
        status_since: Timestamp(required(item, "statusSince")? / 1_000),
        spawned_at: Timestamp(required(item, "spawnedAt")? / 1_000),
        last_activity: at(item, "lastActivity")?,
        attribution_ttl: secs(item, "attributionTtl")?,
        maximum_lifetime: secs(item, "maximumLifetime")?,
        inactivity_tolerance: secs(item, "inactivityTolerance")?,
        vendor: optional(item, "vendor")?
            .map(|v| SshProvider::try_from(v).map_err(serialize))
            .transpose()?,
        instance_id: optional(item, "instanceId")?.map(WorkerInstanceId),
    })
}

/// `<stage>-workers`, keyed by `id`, no index: a handful of rows made by hand. Times are stored in
/// milliseconds, and `None` is an absent attribute. Every write is conditional, so no two of them
/// can undo each other.
pub struct DDBWorkerRepository {
    client: Client,
    table: String,
}

impl DDBWorkerRepository {
    pub fn new(client: Client, table: String) -> Self {
        Self { client, table }
    }

    /// The write both claims share: `Terminated` at the generation that was read becomes
    /// `Starting` at the next one. `None` when the condition fails (somebody got there first).
    async fn claim_row(
        &self,
        slot: &Worker,
        machine: Option<(&SshProvider, &WorkerInstanceId)>,
        now: Timestamp,
    ) -> Result<Option<Worker>, WorkerError> {
        // a claim with no machine clears an old one: the row names what it holds now
        let set = match machine {
            Some(_) => {
                "SET #status = :starting, #generation = :next, statusSince = :now, \
                 spawnedAt = :now, lastActivity = :now, vendor = :vendor, instanceId = :instance"
            }
            None => {
                "SET #status = :starting, #generation = :next, statusSince = :now, \
                 spawnedAt = :now, lastActivity = :now REMOVE vendor, instanceId"
            }
        };
        let mut update = self
            .client
            .update_item()
            .table_name(&self.table)
            .key("id", s(&slot.id.0))
            .condition_expression("#status = :terminated AND #generation = :read")
            .update_expression(set);
        if let Some((vendor, instance)) = machine {
            update = update
                .expression_attribute_values(":vendor", s(&vendor.0))
                .expression_attribute_values(":instance", s(&instance.0));
        }
        let claimed = update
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
            Ok(out) => worker_of(
                &out.attributes
                    .ok_or_else(|| serialize("update returned no attributes"))?,
            )
            .map(Some),
            Err(e) if is_condition_failed(&e) => Ok(None),
            Err(e) => Err(disconnected(e)),
        }
    }
}

impl WorkerRepository for DDBWorkerRepository {
    async fn get(&self, id: &WorkerId) -> Result<Worker, WorkerError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .key("id", s(&id.0))
            .consistent_read(true)
            .send()
            .await
            .map_err(disconnected)?;
        let item = out
            .item
            .ok_or_else(|| RepositoryError::NotFound(id.clone()))?;
        worker_of(&item)
    }

    async fn list(&self) -> Result<Vec<Worker>, WorkerError> {
        let mut slots = Vec::new();
        let mut start = None;
        loop {
            let out = self
                .client
                .scan()
                .table_name(&self.table)
                .consistent_read(true)
                .set_exclusive_start_key(start)
                .send()
                .await
                .map_err(disconnected)?;
            for item in out.items.unwrap_or_default() {
                slots.push(worker_of(&item)?);
            }
            match out.last_evaluated_key {
                Some(key) if !key.is_empty() => start = Some(key),
                _ => break,
            }
        }
        slots.sort_by(|a, b| a.id.0.cmp(&b.id.0));
        Ok(slots)
    }

    async fn claim(&self, engine: Engine, now: Timestamp) -> Result<Worker, WorkerError> {
        let mut free: Vec<Worker> = self
            .list()
            .await?
            .into_iter()
            .filter(|w| w.engine == engine && w.is_free())
            .collect();
        shuffle(&mut free);

        for slot in free {
            // `None`: somebody took this one first, the next
            if let Some(claimed) = self.claim_row(&slot, None, now).await? {
                return Ok(claimed);
            }
        }
        Err(RepositoryError::Conflict(format!(
            "no free {engine:?} slot: the limit of what can run at once is reached"
        )))
    }

    async fn claim_slot(
        &self,
        id: &WorkerId,
        vendor: &SshProvider,
        instance: &WorkerInstanceId,
        now: Timestamp,
    ) -> Result<Worker, WorkerError> {
        let slot = self.get(id).await?;
        if !slot.is_free() {
            return Err(RepositoryError::Conflict(format!("{id} is not free")));
        }
        self.claim_row(&slot, Some((vendor, instance)), now)
            .await?
            // somebody took it between the read and the write
            .ok_or_else(|| RepositoryError::Conflict(format!("{id} was claimed first")))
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
            Err(e) => Err(disconnected(e)),
        }
    }

    async fn renew_generation(
        &self,
        id: &WorkerId,
        generation: Generation,
        now: Timestamp,
    ) -> Result<Option<Worker>, WorkerError> {
        let result = self
            .client
            .update_item()
            .table_name(&self.table)
            .key("id", s(&id.0))
            .condition_expression("#generation = :generation AND #status IN (:starting, :active)")
            .update_expression("SET #generation = :next, spawnedAt = :now, lastActivity = :now")
            .expression_attribute_names("#status", "status")
            .expression_attribute_names("#generation", "generation")
            .expression_attribute_values(":generation", n(generation.0))
            .expression_attribute_values(":next", n(generation.next().0))
            .expression_attribute_values(":starting", s(WorkerStatus::Starting))
            .expression_attribute_values(":active", s(WorkerStatus::Active))
            .expression_attribute_values(":now", n(to_ms(now)))
            .return_values(ReturnValue::AllNew)
            .send()
            .await;
        match result {
            Ok(out) => worker_of(
                &out.attributes
                    .ok_or_else(|| serialize("update returned no attributes"))?,
            )
            .map(Some),
            Err(e) if is_condition_failed(&e) => Ok(None),
            Err(e) => Err(disconnected(e)),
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
            Err(e) => Err(disconnected(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_made_by_hand_is_a_free_slot() {
        let item: Item = [
            ("id", s("4090-1")),
            ("engine", s("rtx4090")),
            ("status", s("terminated")),
            ("generation", n(0)),
            ("statusSince", n(0)),
            ("spawnedAt", n(0)),
            ("maximumLifetime", n(28_800)),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect();
        let slot = worker_of(&item).unwrap();
        assert_eq!(slot.status, WorkerStatus::Terminated);
        assert!(slot.vendor.is_none() && slot.instance_id.is_none());
        assert_eq!(slot.maximum_lifetime().0, 28_800);
    }
}

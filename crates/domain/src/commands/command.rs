use std::ops::Add;

use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    commands::{
        command::Action::Network, compute::ComputeArgs, inference::InferenceBatch,
        network::NetworkArgs,
    },
    errors::DomainError,
    storyboard::prepared::Prepared,
};
use pkg::{
    macros::{displayable, id_type},
    types::{
        time::{Second, Timestamp},
        unit::{self, Index0, INDEX_ZERO},
    },
};

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq)]
pub enum CommandStage {
    #[serde(rename = "in_progress")]
    InProgress,
    // Running is skipped
    // we use InProgress { started_at: Some } to mark its Running
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "failed")]
    Failed,
}
displayable!(CommandStage);
id_type!(ActionId);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Progression {
    total: unit::Index0,
    progress: unit::Index0,
    finished_at: Option<Timestamp>,
    failed_at: Option<Timestamp>,
    err: Option<DomainError>,
}

impl Progression {
    pub fn new(total: unit::Index0, progress: unit::Index0) -> Self {
        Self {
            total,
            progress,
            finished_at: None,
            failed_at: None,
            err: None,
        }
    }

    pub fn start(&mut self) {}

    pub fn fail(&mut self, err: &DomainError) {
        self.failed_at = Some(Timestamp::now());
        self.err = Some(err.clone());
    }

    pub fn increment(&mut self) {
        let now = Timestamp::now();
        self.progress.next();
        if self.is_done() {
            self.finished_at = Some(now);
        }
    }

    /// index of the step to run next, which is also how many are finished.
    pub fn next_index(&self) -> usize {
        self.progress.idx()
    }

    pub fn is_failed(&self) -> bool {
        !self.failed_at.is_none()
    }

    pub fn is_done(&self) -> bool {
        self.failed_at.is_none() && self.progress == self.total
    }

    pub fn is_started(&self) -> bool {
        self.progress.gt(&INDEX_ZERO)
    }
}

const DEFAULT_TTL_SECONDS: Second = Second(86400);

fn default_expire() -> Timestamp {
    Timestamp::now()
        .utc()
        .map(|now| Timestamp::from(now.add(DEFAULT_TTL_SECONDS.to_delta())))
        .unwrap_or_else(Timestamp::now)
}

fn deserialize_expire<'de, D>(deserializer: D) -> Result<Timestamp, D::Error>
where
    D: Deserializer<'de>,
{
    let expire = Option::<Timestamp>::deserialize(deserializer)?;
    Ok(expire.unwrap_or_else(default_expire))
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CommandDomain {
    #[serde(default = "default_expire", deserialize_with = "deserialize_expire")]
    expire_at: Timestamp,
    pub action_id: ActionId,
    pub priority: u64,
    pub stage: CommandStage,
    pub created_at: Timestamp,
    #[serde(flatten)]
    pub action: Action,
    pub progress: Progression,
}

impl CommandDomain {
    pub fn network(action_id: ActionId, args: NetworkArgs, priority: u64) -> Self {
        let now = chrono::Utc::now();
        let expire_at: Timestamp = now.add(DEFAULT_TTL_SECONDS.to_delta()).into();
        Self {
            expire_at,
            action_id,
            progress: Progression {
                total: Index0(1),
                progress: Index0(0),
                finished_at: None,
                failed_at: None,
                err: None,
            },
            priority,
            stage: CommandStage::InProgress,
            action: Network(args),
            created_at: now.into(),
        }
    }
    /// one progress step per task, so at least one task is required.
    pub fn inference(
        action_id: ActionId,
        tasks: Vec<Prepared>,
        priority: u64,
        now: Timestamp,
    ) -> Result<Self, DomainError> {
        if tasks.is_empty() {
            return Err(DomainError::ValidationError(
                "tasks must not be empty".into(),
            ));
        }
        let progress = Progression::new(Index0::from(tasks.len()), INDEX_ZERO);
        Ok(Self {
            expire_at: Timestamp(now.0 + DEFAULT_TTL_SECONDS.0),
            action_id,
            priority,
            stage: CommandStage::InProgress,
            created_at: now,
            action: Action::InferenceT2I(InferenceBatch { tasks }),
            progress,
        })
    }

    pub fn status(&self) -> String {
        let s = match self.stage {
            CommandStage::Completed => "completed",
            CommandStage::Cancelled => "cancelled",
            CommandStage::Failed => "failed",
            CommandStage::InProgress => {
                if self.progress.is_started() {
                    "running"
                } else {
                    "in_queue"
                }
            }
        };
        String::from(s)
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "action", content = "data", rename_all = "lowercase")]
pub enum Action {
    InferenceT2I(InferenceBatch),
    // InferenceI2V(InferenceBatch),
    Network(NetworkArgs),
    Compute(ComputeArgs),
}

#[cfg(test)]
mod tests {
    use pkg::types::unit;

    use super::Progression;

    #[test]
    fn test_increment() -> std::io::Result<()> {
        let progress = &mut Progression::new(unit::Index0(10), unit::Index0(0));
        progress.increment();
        assert!(!progress.is_done());
        Ok(())
    }

    #[test]
    fn test_done() -> std::io::Result<()> {
        let progress = &mut Progression::new(unit::Index0(1), unit::Index0(0));
        progress.increment();
        assert!(progress.is_done());
        Ok(())
    }
}

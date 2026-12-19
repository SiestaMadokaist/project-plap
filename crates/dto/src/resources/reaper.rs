use domain::worker::{plan::HealReason, Platform, ReapReason, WorkerId, WorkerInstanceId};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// The reaper's trigger: which platform to look at in this run. `local` is refused: nothing
/// spawns it, so nothing reaps it.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ReapPayload {
    pub platform: Platform,
}
json_type!(ReapPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ReapedWorker {
    pub worker: WorkerId,
    pub instance: WorkerInstanceId,
    pub reason: ReapReason,
}

/// a slot the run set right
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct HealedWorker {
    pub worker: WorkerId,
    pub why: HealReason,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ReapResponse {
    pub reaped: Vec<ReapedWorker>,
    pub healed: Vec<HealedWorker>,
    /// active, and nobody's: told, not ended
    pub orphans: Vec<WorkerInstanceId>,
    /// what could not be done, an instance or a slot; the next run tries again
    pub failures: Vec<String>,
}
impl DTO for ReapResponse {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_payload_is_what_the_schedule_sends() {
        let ec2: ReapPayload = serde_json::json!({"platform": "ec2"}).try_into().unwrap();
        let dash: ReapPayload = serde_json::json!({"platform": "dash"}).try_into().unwrap();
        assert_eq!(ec2.platform, Platform::Ec2);
        assert_eq!(dash.platform, Platform::Dash);
    }

    #[test]
    fn a_platform_that_is_not_known_is_refused() {
        let bad: Result<ReapPayload, _> = serde_json::json!({"platform": "gcp"}).try_into();
        assert!(bad.is_err());
        let none: Result<ReapPayload, _> = serde_json::json!({}).try_into();
        assert!(none.is_err());
    }
}

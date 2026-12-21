use domain::{commands::dash::DashInstanceId, worker::startup::DashProfile};
use pkg::{auth::claims::WorkerId, json_type, types::time::Timestamp};
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Body of `POST /hq/compute/dash/spawn`: nothing to pick yet, dash's create call is untried.
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct SpawnDashPayload {}
json_type!(SpawnDashPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SpawnDashResponse {
    pub instance_id: DashInstanceId,
}
impl DTO for SpawnDashResponse {}

/// Body of `POST /hq/compute/dash/init`: set up one rented machine.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InitDashPayload {
    pub instance_id: DashInstanceId,
    pub profile: DashProfile,
}
json_type!(InitDashPayload);

/// The token is the machine's: it is not in here.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InitDashResponse {
    /// the slot it was given
    pub worker: WorkerId,
    /// when the machine's token stops working, unix seconds
    pub expires_at: Timestamp,
}
impl DTO for InitDashResponse {}

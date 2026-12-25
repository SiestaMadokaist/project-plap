use domain::commands::dash::DashInstanceId;
use pkg::json_type;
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

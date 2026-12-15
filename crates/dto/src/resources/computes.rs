use domain::commands::compute::{
    ComputeArgs, ComputeCommand, ComputeInstance, ComputeInstanceID, ComputeRegion,
};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ComputeDTO(pub ComputeInstance);
impl DTO for ComputeDTO {}

/// Body of `POST /hq/instance/launch`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LaunchPayload {
    /// `true` launches a spot instance, `false` launches on-demand.
    pub spot: bool,
    /// Which of the caller's configured launch configs to use.
    pub region: ComputeRegion,
}
json_type!(LaunchPayload);

/// Body of `POST /hq/instance/control`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ComputeControlPayload(pub ComputeArgs);
json_type!(ComputeControlPayload);

/// Body of `POST /hq/instance/list`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ComputeListPayload {
    pub region: ComputeRegion,
}
json_type!(ComputeListPayload);

/// Response of `POST /hq/instance/list`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ComputeListResponse {
    pub instances: Vec<ComputeInstance>,
}
impl DTO for ComputeListResponse {}

/// Body of `POST /hq/compute/list`: nothing to say, it lists the GPU instances there are.
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct InstanceListPayload {}
json_type!(InstanceListPayload);

/// Body of `POST /hq/compute/spawn`: only what the caller picks. What it launches from (image or
/// launch template) is the api's own setting, and where to let in (the caller's address) is read
/// from the request.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SpawnPayload {
    /// e.g. `g6.xlarge`; it has to be one the control plane allows
    pub instance_type: Option<String>,
    /// a spot instance is cheaper and can't be stopped, only terminated
    #[serde(default)]
    pub spot: bool,
}
json_type!(SpawnPayload);

/// Body of `POST /hq/compute/control`: one instance of those `list` gave. `start` and `reboot`
/// let the caller's address in first, as it is now.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstanceControlPayload {
    pub instance_id: ComputeInstanceID,
    pub command: ComputeCommand,
}
json_type!(InstanceControlPayload);

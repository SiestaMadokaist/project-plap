use std::{env::VarError, net::IpAddr};

use serde::{Deserialize, Serialize};

use pkg::macros::{displayable, id_type};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ComputeRegion {
    #[serde(rename = "ap-southeast-1")]
    AwsApSoutheast1,
    #[serde(rename = "ap-southeast-2")]
    AWSApSoutheast2,
    #[serde(rename = "ap-southeast-3")]
    AWSApSoutheast3,
    #[serde(rename = "us-east-1")]
    AWSUsEast1,
}
displayable!(ComputeRegion);

impl ComputeRegion {
    pub fn from_env(s: String) -> Result<ComputeRegion, VarError> {
        let invalid_msg = format!("invalid region: {}", s);
        ComputeRegion::try_from(s.as_str()).map_err(|_| VarError::NotUnicode(invalid_msg.into()))
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ComputeInstance {
    pub ip: Option<IpAddr>,
    pub id: ComputeInstanceID,
    pub is_spot: bool,
    pub status: String, // idk, if ec2 has enum for status just return it.
    #[serde(rename = "type")]
    pub tipe: String,
    /// the worker it was launched for, from its tag; `None` when it was launched by hand
    #[serde(default)]
    pub owner: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, thiserror::Error)]
pub enum ComputeError {
    #[error("Region {0} is not configured")]
    InvalidRegion(String),
}

impl TryFrom<&str> for ComputeRegion {
    type Error = ComputeError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "ap-southeast-1" => Ok(ComputeRegion::AwsApSoutheast1),
            "ap-southeast-2" => Ok(ComputeRegion::AWSApSoutheast2),
            "ap-southeast-3" => Ok(ComputeRegion::AWSApSoutheast3),
            "us-east-1" => Ok(ComputeRegion::AWSUsEast1),
            other => Err(ComputeError::InvalidRegion(other.to_string())),
        }
    }
}

impl std::str::FromStr for ComputeRegion {
    type Err = ComputeError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value.try_into()
    }
}

/// A launch template, by id, and the version of it to use (`"$Latest"`, `"$Default"` or a number).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchTemplate {
    pub id: String,
    pub version: Option<String>,
}

/// What the api launches GPU instances from: the deployment's choice, never the caller's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GpuPreset {
    pub image_id: Option<String>,
    pub launch_template: Option<LaunchTemplate>,
}

/// Which market a machine is bought on. It is a policy, not a flag: what is asked for is not always
/// what is available, and spot capacity is often not.
///
/// - `OnDemand`: on-demand only; no capacity is an error.
/// - `Spot`: spot only; no capacity is an error.
/// - `PreferSpot` (the default): spot first, and on-demand if spot has no capacity
///   (`DomainError::NoCapacity`). Only that error falls back: any other is the spawn's failure. The
///   slot stays claimed through the fallback (same token, same generation); the market is a
///   property of the machine, not of the slot. If on-demand has no capacity either, the spawn fails
///   with `NoCapacity` and the slot is given back.
///
/// It replaces `SpawnRequest::spot` and `SpawnPayload::spot` when the spawn usecase is migrated
/// (`todos/feats/workers-are-slots.md`, step 6). A spot instance is a persistent request that stops on
/// interruption, so it can be stopped and started (a quick break costs a disk, not a machine).
///
/// **For the frontend session:** the user must be told, wherever this is chosen, that spot is
/// cheaper but AWS can take the machine back at any time (a job running on it is lost), and that
/// `PreferSpot` may therefore end up on either. After a spawn, say which one it got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Market {
    OnDemand,
    Spot,
    #[default]
    PreferSpot,
}

/// What a caller chooses when it launches an instance: the part of EC2's `RunInstances` input
/// the control plane takes. It launches from an image or a template, and everything else (user
/// data, instance profile, security groups, tags) is the control plane's or the template's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnRequest {
    pub image_id: Option<String>,
    pub instance_type: Option<String>,
    pub launch_template: Option<LaunchTemplate>,
    /// a spot instance can't be stopped, only terminated
    #[serde(default)]
    pub spot: bool,
    /// whitelisted in the security group before the launch
    pub ip: Option<IpAddr>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ComputeArgs {
    pub instance_id: ComputeInstanceID,
    pub command: ComputeCommand,
    pub region: ComputeRegion,
}
id_type!(ComputeInstanceID);

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ComputeCommand {
    Start,
    Terminate,
    Stop,
    Reboot,
}

/// Per-region provisioning inputs for [`EC2::launch`]. The launch template
/// (created in terraform) carries the AMI, instance type, key pair, IAM profile,
/// security groups and spot-market options; only `user_data` is overridden.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchConfig {
    pub region: ComputeRegion,
    pub template_id: String,
    pub image_id: String,
    /// `None` resolves to the template's default version.
    pub template_version: Option<String>,
}

#[cfg(test)]
mod tests {
    use crate::commands::compute::{ComputeArgs, ComputeCommand, ComputeRegion, Market};

    #[test]
    fn the_market_prefers_spot_unless_told_otherwise() {
        assert_eq!(Market::default(), Market::PreferSpot);
    }

    #[test]
    fn the_market_is_written_in_snake_case() {
        let all = [Market::OnDemand, Market::Spot, Market::PreferSpot];
        let json = serde_json::to_string(&all).unwrap();
        assert_eq!(json, r#"["on_demand","spot","prefer_spot"]"#);
    }

    #[test]
    fn shape_test() {
        let buffer = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../samples/inputs/jsons/domain/commands/compute.json"
        ))
        .expect("file not found");
        let command: ComputeArgs = serde_json::from_slice(&buffer).expect("failed to serialize");
        assert_eq!(command.command, ComputeCommand::Terminate);
        assert_eq!(command.region, ComputeRegion::AWSUsEast1);
        assert_eq!(command.instance_id.0, "test123");
    }
}

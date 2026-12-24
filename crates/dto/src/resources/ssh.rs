use std::net::IpAddr;

use domain::{
    commands::ssh::{HostKey, SshProvider},
    worker::{startup::DashProfile, WorkerInstanceId},
};
use pkg::{auth::claims::WorkerId, json_type, types::time::Timestamp};
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Body of `POST /hq/compute/ssh/init`: set up a machine rented by hand anywhere.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InitSshPayload {
    /// where it was rented (`dash`): names the key kept for it, and is in the Discord message
    /// when the slot ends
    pub provider: SshProvider,
    pub ip: IpAddr,
    pub port: u16,
    pub login: InitSshLogin,
    /// checked before any password is sent, when given (`HostKey`)
    #[serde(default)]
    pub host_key: Option<HostKey>,
    pub profile: DashProfile,
}
json_type!(InitSshPayload);

/// How the api logs in. **A password is a secret**: it is used once, and it is in no log, no
/// error and no response (`Debug` is written by hand). The key is not in the request: it is
/// the one kept for `provider`.
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum InitSshLogin {
    Password {
        username: String,
        password: String,
    },
    /// log in as `username` with the private key kept for the provider (`SshKeys`)
    Key {
        username: String,
    },
}

impl std::fmt::Debug for InitSshLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InitSshLogin::Password { username, .. } => f
                .debug_struct("Password")
                .field("username", username)
                .field("password", &"<redacted>")
                .finish(),
            InitSshLogin::Key { username } => {
                f.debug_struct("Key").field("username", username).finish()
            }
        }
    }
}

/// The token is the machine's: it is not in here.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InitSshResponse {
    /// the slot it was given, or already held
    pub worker: WorkerId,
    /// when the machine's token stops working, unix seconds. Every init moves it: a full
    /// `maximum_lifetime` from now.
    pub expires_at: Timestamp,
}
impl DTO for InitSshResponse {}

/// Body of `POST /hq/compute/ssh/renew`: give a machine that is set up more time. The login is
/// asked for again because the api keeps none.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RenewSshPayload {
    /// the id the machine holds its slot under (`is_plain_instance_id`)
    pub instance_id: WorkerInstanceId,
    /// names the key kept for it, when `login` is a key
    pub provider: SshProvider,
    pub ip: IpAddr,
    pub port: u16,
    pub login: InitSshLogin,
    #[serde(default)]
    pub host_key: Option<HostKey>,
}
json_type!(RenewSshPayload);

/// The token is the machine's: it is not in here.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RenewSshResponse {
    /// the slot it holds
    pub worker: WorkerId,
    /// when the new token stops working, unix seconds
    pub expires_at: Timestamp,
}
impl DTO for RenewSshResponse {}

/// Body of `POST /hq/compute/ssh/reset`: free ssh slots, so another machine can be set up.
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ResetSshPayload {
    /// the slot to free; `None` (`{}`) is every held ssh slot
    #[serde(default)]
    pub worker: Option<WorkerId>,
}
json_type!(ResetSshPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ResetSshResponse {
    /// the slots this call freed; empty when there was nothing held
    pub freed: Vec<WorkerId>,
}
impl DTO for ResetSshResponse {}

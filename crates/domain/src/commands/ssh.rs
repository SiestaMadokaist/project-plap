//! Machines we log into by ssh that are on no platform we can ask: rented by hand on whatever
//! dashboard, set up with a login the owner types (`InitSshSvc`). Dash's own endpoint keeps its
//! own types (`commands::dash`).
//!
//! **Nothing here is ever logged, returned or kept**: a password, a key, a token. `Debug` is
//! written by hand for every type that holds one, so that `{:?}` can't print it.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use pkg::types::error::FormatError;
use serde::{Deserialize, Serialize};

use crate::{
    errors::DomainError,
    storyboard::workflow::is_plain,
    worker::{startup::is_plain_instance_id, WorkerInstanceId},
};

/// What the owner calls the place a machine was rented (`dash`, `vast`): a plain name (lowercase
/// letters, digits, `_` and `-`, `workflow::is_plain`), so it is safe in a storage path. It names
/// the key kept for it (`SshKeys::key`), and goes into the machine's instance id and the Discord
/// message when its slot ends. A request names it, never a path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SshProvider(pub String);

impl TryFrom<String> for SshProvider {
    type Error = FormatError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !is_plain(&value) {
            return Err(FormatError::InvalidContent(format!(
                "ssh provider must be lowercase letters, digits, '_' and '-', got {value:?}"
            )));
        }
        Ok(SshProvider(value))
    }
}

impl From<SshProvider> for String {
    fn from(value: SshProvider) -> String {
        value.0
    }
}

impl std::fmt::Display for SshProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// A private key, as the file holds it (OpenSSH text). **Without a passphrase**: the api can't
/// ask for one, so a protected key is refused when it is used. Never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct SshPriv(pub String);

impl std::fmt::Debug for SshPriv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SshPriv(<redacted>)")
    }
}

/// How to log in: with the password of the machine, or with the key kept for its provider.
#[derive(Clone, PartialEq, Eq)]
pub enum SshLogin {
    Password { username: String, password: String },
    Key { username: String, privkey: SshPriv },
}

impl std::fmt::Debug for SshLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SshLogin::Password { username, .. } => f
                .debug_struct("Password")
                .field("username", username)
                .field("password", &"<redacted>")
                .finish(),
            SshLogin::Key { username, .. } => f
                .debug_struct("Key")
                .field("username", username)
                .field("privkey", &"<redacted>")
                .finish(),
        }
    }
}

/// The fingerprint of the machine's host key as `ssh-keygen -l` prints it (`SHA256:...`), taken
/// from the provider's dashboard when it shows one. **Unknown: whether dashboards show it in
/// that form;** if one doesn't, it is left out and the key is not checked (PARKED(dash-host-key)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostKey(pub String);

/// Everything `RemoteShell::run_as` needs to reach one machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshTarget {
    pub ip: IpAddr,
    pub port: u16,
    pub login: SshLogin,
    /// when set, a machine that shows another key is refused before any password is sent
    pub host_key: Option<HostKey>,
}

impl SshTarget {
    /// The api connects to whatever address it is given, so it refuses the ones that are not on
    /// the public internet: loopback, private, link-local (the metadata address among them),
    /// carrier-grade NAT (100.64.0.0/10), unspecified, multicast, broadcast, documentation, and
    /// the IPv6 equivalents (unique local, link-local, and IPv4-mapped ones judged as the IPv4
    /// they hold). `NotAllowed`. Pure.
    pub fn assert_public(&self) -> Result<(), DomainError> {
        let public = match self.ip {
            IpAddr::V4(ip) => is_public_v4(ip),
            IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
                Some(ip) => is_public_v4(ip),
                None => is_public_v6(ip),
            },
        };
        if !public {
            return Err(DomainError::NotAllowed(format!(
                "connecting to {}: it is not a public address",
                self.ip
            )));
        }
        Ok(())
    }
}

/// The instance id of a machine: `<provider>-<ip>-<port>` (`dash-203.0.113.5-22`), with `:` of an
/// IPv6 address written as `_`, so it passes `is_plain_instance_id` (at most 64 characters: a
/// longer one is `ValidationError`). The same machine is the same id, which is how a second init
/// finds the slot it already holds. The name is in the id instead of a column of the worker
/// row, so the table does not change. Pure.
pub fn ssh_instance_id(
    provider: &SshProvider,
    ip: IpAddr,
    port: u16,
) -> Result<WorkerInstanceId, DomainError> {
    let ip = ip.to_string().replace(':', "_");
    let id = WorkerInstanceId(format!("{provider}-{ip}-{port}"));
    if !is_plain_instance_id(&id) {
        return Err(DomainError::ValidationError(format!(
            "not an instance id (at most 64 characters): {}",
            id.0
        )));
    }
    Ok(id)
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let special = ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_documentation()
        // "this network", the unspecified address among them
        || a == 0
        // carrier-grade NAT
        || (a == 100 && (64..128).contains(&b))
        // protocol assignments, benchmarking, reserved
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240;
    !special
}

/// Only global unicast (`2000::/3`) is taken, which leaves out loopback, unspecified, unique
/// local, link-local, multicast and the prefixes that carry an IPv4 address inside (NAT64).
fn is_public_v6(ip: Ipv6Addr) -> bool {
    let [a, b, ..] = ip.segments();
    let special = (a == 0x2001 && b < 0x0200) // protocol assignments, Teredo among them
        || (a == 0x2001 && b == 0x0db8) // documentation
        || a == 0x2002 // 6to4: an IPv4 address inside
        || (a == 0x3fff && b < 0x1000); // documentation
    (a & 0xe000) == 0x2000 && !special
}

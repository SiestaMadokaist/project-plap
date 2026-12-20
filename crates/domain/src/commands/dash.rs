use std::net::IpAddr;

use pkg::macros::id_type;
use serde::{Deserialize, Serialize};

// A machine's id, in dash's words.
id_type!(DashInstanceId);

/// A machine on dash, as dash tells it. The fields are what the reaper needs; fill in the rest
/// from dash's API when it is known. Dash's own words stay here and in `infras::dash`: nothing
/// outside maps from them but `infras::platforms::dash`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashInstance {
    pub id: DashInstanceId,
    /// the worker it was spawned for, if dash can carry that (a label or a name)
    pub owner: Option<String>,
    /// dash's own word for it; see `DashClient::list`, which only gives running ones
    pub status: String,
}

/// What it takes to start a machine on dash. Dash's own parameters (the offer or GPU, the template,
/// the region) go here once its API is known; for now, only what is ours.
///
/// Dash takes no startup script and no custom image, so nothing here can carry the worker's
/// token: that is pushed over ssh once the machine is reachable (see `DashSshEndpoint`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashSpawn {
    /// the worker (slot) it is for, as dash can carry it (a label or a name), so that `DashInstance::owner`
    /// can tell it back. A machine dash can't label is an orphan to the reaper.
    pub owner: String,
}

/// How to ssh into one dash machine, as dash's endpoint tells it (`DashClient::ssh_endpoint`).
/// It is per machine, with a password dash made for it: there is no key of ours to keep.
///
/// **The password is a secret.** It is read when needed and used, never stored, never logged, and
/// never put in anything that is kept (a queue message, a workflow's state, an error). `Debug` is
/// written by hand so that it can't be printed by accident, as `PlapEc2` does for its key.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct DashSshEndpoint {
    pub ip: IpAddr,
    pub port: u16,
    pub username: String,
    pub password: String,
    /// why dash can't be reached yet; nothing (absent, `null` or empty) once it can. It is what a
    /// machine that is still booting says, which takes 2 to 3 minutes.
    #[serde(default)]
    pub unreachable_reason: Option<String>,
}

impl DashSshEndpoint {
    /// Whether it can be connected to now: `unreachable_reason` is absent, `null` or empty. A
    /// machine that is not reachable is not a failure: it is one still booting, to poll again.
    pub fn is_reachable(&self) -> bool {
        todo!("dash: no unreachable_reason, or an empty one")
    }
}

impl std::fmt::Debug for DashSshEndpoint {
    fn fmt(&self, _f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        todo!("dash: everything but the password")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(reason: &str) -> DashSshEndpoint {
        serde_json::from_str(&format!(
            r#"{{"ip":"203.0.113.7","port":2222,"username":"root","password":"hunter2-per-machine","unreachable_reason":{reason}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn dashs_answer_is_read_as_it_is_sent() {
        let e = endpoint("null");
        assert_eq!(e.ip, "203.0.113.7".parse::<IpAddr>().unwrap());
        assert_eq!(e.port, 2222);
        assert_eq!(e.username, "root");
        assert_eq!(e.password, "hunter2-per-machine");
        assert_eq!(e.unreachable_reason, None);
    }

    #[test]
    fn a_missing_reason_is_read_as_none() {
        let e: DashSshEndpoint =
            serde_json::from_str(r#"{"ip":"203.0.113.7","port":22,"username":"u","password":"p"}"#)
                .unwrap();
        assert_eq!(e.unreachable_reason, None);
    }

    #[test]
    #[ignore = "dash: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    fn it_is_reachable_with_no_reason_or_an_empty_one() {
        assert!(endpoint("null").is_reachable());
        assert!(endpoint(r#""""#).is_reachable());
    }

    #[test]
    #[ignore = "dash: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    fn it_is_not_reachable_while_dash_says_why() {
        assert!(!endpoint(r#""instance is starting""#).is_reachable());
    }

    #[test]
    #[ignore = "dash: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    fn the_password_never_shows_in_debug() {
        let text = format!("{:?}", endpoint("null"));
        assert!(!text.contains("hunter2-per-machine"), "{text}");
        assert!(text.contains("203.0.113.7"), "{text}");
    }
}

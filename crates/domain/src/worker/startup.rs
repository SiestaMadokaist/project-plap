//! What it takes to start a worker's machine from a signed ticket (`StartupSvc`): the pure
//! decisions, so the usecase only has to do the I/O in order.

use pkg::types::time::{Second, Timestamp};
use serde::Deserialize;

use crate::{
    errors::DomainError,
    worker::{Platform, Worker, WorkerInstanceId, WorkerStatus},
};

/// How far from now a ticket's `iat` may be, either way (our clock and the signer's differ a
/// little). A ticket is on its way for the length of an ssh login, so this is short on purpose:
/// it is the whole window in which a captured ticket can be used again. Seconds.
pub const TICKET_WINDOW: Second = Second(60);

/// Where, in the model storage (private), the list of what a dash machine downloads is. Not a
/// secret and not personal: what is in the bucket is.
pub const MANIFEST_PATH: &str = "comfyui/setup/dash/manifest.json";

/// `|now - iat| <= TICKET_WINDOW`. A ticket from the future (beyond the window) is stale too.
pub fn ticket_is_fresh(iat: Timestamp, now: Timestamp) -> bool {
    now.0
        .checked_sub(iat.0)
        .is_some_and(|d| d.unsigned_abs() <= TICKET_WINDOW.0 as u64)
}

/// What a ticket does to the slot it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupStep {
    /// the slot is free: take it for the machine (`Terminated -> Starting`, `generation + 1`,
    /// `instance_id` set)
    Claim,
    /// the slot is held, and by this machine (`Starting` or `Active`, `instance_id` its own): the
    /// first attempt failed half-way, or the response was lost. Give it a token for the *same*
    /// generation; never bump it.
    Reissue,
}

/// Decides from the slot the ticket names, and the other dash slots. Refused (`NotAllowed`, one
/// message for all of them):
/// - a platform that is not `Dash` (EC2 gets its token in its user-data, `Local`'s is made by hand);
/// - a held slot that is another machine's, or that names none: it is not this ticket's to open;
/// - a free slot, for a machine that **already holds another slot**: one machine, one slot. (The
///   machine is named in the ticket, so a second slot for it can only be a mistake, and it would
///   be judged by the reaper on its own, idle, activity.)
///
/// `others` is only read for a free slot; the caller can leave it empty for a held one.
pub fn startup_step(
    slot: &Worker,
    others: &[Worker],
    instance: &WorkerInstanceId,
) -> Result<StartupStep, DomainError> {
    let refused = || DomainError::NotAllowed("startup".into());
    if slot.platform != Platform::Dash {
        return Err(refused());
    }
    match slot.status {
        WorkerStatus::Starting | WorkerStatus::Active => {
            if slot.instance_id.as_ref() == Some(instance) {
                Ok(StartupStep::Reissue)
            } else {
                Err(refused())
            }
        }
        WorkerStatus::Terminated => {
            let held_elsewhere = others.iter().any(|w| {
                w.id != slot.id
                    && w.platform == Platform::Dash
                    && w.status != WorkerStatus::Terminated
                    && w.instance_id.as_ref() == Some(instance)
            });
            if held_elsewhere {
                Err(refused())
            } else {
                Ok(StartupStep::Claim)
            }
        }
    }
}

/// What a dash instance id may look like: 1 to 64 of letters, digits, `-`, `_`, `.`. It is signed
/// into the ticket and written to a row, so it is held to the plainest shape.
pub fn is_plain_instance_id(id: &WorkerInstanceId) -> bool {
    (1..=64).contains(&id.0.len())
        && id
            .0
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// How long a token for this slot may live: what is left of its `maximum_lifetime`, counted from
/// `spawned_at` (our own clock, the reaper's), so a token never outlives its machine, and a retry
/// near the end gets less, not a fresh three hours. `None` when nothing is left.
pub fn token_lifetime(worker: &Worker, now: Timestamp) -> Option<Second> {
    let end = worker
        .spawned_at
        .0
        .saturating_add(worker.maximum_lifetime().0);
    let left = end.saturating_sub(now.0);
    (left > 0).then_some(Second(left))
}

/// What a dash machine downloads before it starts, kept as a JSON file in the model storage at
/// [`MANIFEST_PATH`] so that adding a file is an upload and not a deploy.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StartupManifest {
    pub files: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ManifestEntry {
    /// where the machine saves it, relative to its own folder (`profiles/h3-h200.profile`): no
    /// leading `/` and no `..` (checked when the manifest is read; the machine checks it again)
    pub path: String,
    /// where it is in the model storage
    pub key: String,
    /// checked by the machine after the download, when set
    #[serde(default)]
    pub sha256: Option<String>,
}

/// A path that stays inside the folder it is joined to: relative, no empty part, no `.` or `..`,
/// no backslash, no control character. Used for what the machine will write (`path`) and checked
/// again by the machine, which does not trust the api either.
pub fn is_plain_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}

impl StartupManifest {
    /// Reads the manifest file. A manifest that is not JSON, or has a `path` that is not plain, or a
    /// `sha256` that is not 64 hex digits, is refused whole: a machine that is given half a list
    /// starts as something nobody meant.
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        let manifest: Self = serde_json::from_str(text)
            .map_err(|e| DomainError::Serialize(format!("startup manifest: {e}")))?;
        for entry in &manifest.files {
            if !is_plain_path(&entry.path) {
                return Err(DomainError::ValidationError(format!(
                    "startup manifest: not a plain path: {}",
                    entry.path
                )));
            }
            if entry.key.is_empty() {
                return Err(DomainError::ValidationError(format!(
                    "startup manifest: {} has no key",
                    entry.path
                )));
            }
            if let Some(sha) = &entry.sha256 {
                if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(DomainError::ValidationError(format!(
                        "startup manifest: bad sha256 for {}",
                        entry.path
                    )));
                }
            }
        }
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use pkg::{auth::claims::WorkerId, types::unit::Generation};

    use super::*;

    fn worker(platform: Platform, status: WorkerStatus, spawned_at: i64) -> Worker {
        Worker {
            id: WorkerId("dash1".into()),
            platform,
            status,
            generation: Generation(3),
            status_since: Timestamp(spawned_at),
            spawned_at: Timestamp(spawned_at),
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            last_activity: None,
            instance_id: None,
        }
    }

    #[test]
    fn a_ticket_is_fresh_within_the_window_either_way_and_not_past_it() {
        let now = Timestamp(1_000);
        assert!(ticket_is_fresh(Timestamp(1_000), now));
        assert!(ticket_is_fresh(Timestamp(940), now));
        assert!(ticket_is_fresh(Timestamp(1_060), now));
        assert!(!ticket_is_fresh(Timestamp(939), now));
        assert!(!ticket_is_fresh(Timestamp(1_061), now));
        assert!(!ticket_is_fresh(Timestamp(i64::MIN), now));
        assert!(!ticket_is_fresh(Timestamp(i64::MAX), Timestamp(i64::MIN)));
    }

    fn held(
        id: &str,
        instance: Option<&str>,
        status: WorkerStatus,
        spawned: i64,
        g: u64,
    ) -> Worker {
        let mut w = worker(Platform::Dash, status, spawned);
        w.id = WorkerId(id.into());
        w.generation = Generation(g);
        w.instance_id = instance.map(|i| WorkerInstanceId(i.into()));
        w
    }

    fn id(i: &str) -> WorkerInstanceId {
        WorkerInstanceId(i.into())
    }

    fn step(slot: &Worker, others: &[Worker], instance: &str) -> Result<StartupStep, DomainError> {
        startup_step(slot, others, &id(instance))
    }

    #[test]
    fn a_free_slot_is_claimed() {
        let slot = held("dash1", None, WorkerStatus::Terminated, 0, 1);
        let others = [held("dash2", Some("i-other"), WorkerStatus::Active, 0, 1)];
        assert!(matches!(
            step(&slot, &others, "i-abc"),
            Ok(StartupStep::Claim)
        ));
        assert!(matches!(step(&slot, &[], "i-abc"), Ok(StartupStep::Claim)));
    }

    #[test]
    fn a_slot_that_still_names_a_machine_but_was_freed_is_free() {
        let slot = held("dash1", Some("i-old"), WorkerStatus::Terminated, 0, 2);
        assert!(matches!(step(&slot, &[], "i-abc"), Ok(StartupStep::Claim)));
        assert!(matches!(step(&slot, &[], "i-old"), Ok(StartupStep::Claim)));
    }

    #[test]
    fn a_held_slot_is_reissued_to_its_own_machine_whether_starting_or_active() {
        for status in [WorkerStatus::Starting, WorkerStatus::Active] {
            let slot = held("dash1", Some("i-abc"), status, 0, 4);
            assert!(matches!(
                step(&slot, &[], "i-abc"),
                Ok(StartupStep::Reissue)
            ));
        }
    }

    #[test]
    fn a_held_slot_is_refused_to_any_other_machine_and_to_one_it_names_none_of() {
        for status in [WorkerStatus::Starting, WorkerStatus::Active] {
            let other = held("dash1", Some("i-other"), status, 0, 4);
            assert!(step(&other, &[], "i-abc").is_err());
            let none = held("dash1", None, status, 0, 4);
            assert!(step(&none, &[], "i-abc").is_err());
        }
    }

    #[test]
    fn a_machine_that_holds_another_slot_is_not_given_a_second() {
        let slot = held("dash2", None, WorkerStatus::Terminated, 0, 1);
        for status in [WorkerStatus::Starting, WorkerStatus::Active] {
            let others = [held("dash1", Some("i-abc"), status, 0, 4)];
            assert!(step(&slot, &others, "i-abc").is_err());
        }
        // a freed one that names it does not count, nor does another machine's
        let others = [
            held("dash1", Some("i-abc"), WorkerStatus::Terminated, 0, 4),
            held("dash3", Some("i-other"), WorkerStatus::Active, 0, 4),
        ];
        assert!(matches!(
            step(&slot, &others, "i-abc"),
            Ok(StartupStep::Claim)
        ));
        // the slot itself in the list is not "another"
        assert!(matches!(
            step(&slot, std::slice::from_ref(&slot), "i-abc"),
            Ok(StartupStep::Claim)
        ));
    }

    #[test]
    fn only_a_dash_slot_can_be_started_this_way() {
        for platform in [Platform::Ec2, Platform::Local] {
            let mut slot = held("x", None, WorkerStatus::Terminated, 0, 1);
            slot.platform = platform;
            assert!(step(&slot, &[], "i-abc").is_err(), "{platform:?}");
        }
    }

    #[test]
    fn an_instance_id_is_a_plain_word() {
        for ok in ["i-0abc123", "d_1.x", &"a".repeat(64)] {
            assert!(is_plain_instance_id(&id(ok)), "{ok}");
        }
        for bad in ["", "a b", "a/b", "a\nb", "é", &"a".repeat(65)] {
            assert!(!is_plain_instance_id(&id(bad)), "{bad:?}");
        }
    }

    #[test]
    fn the_token_gets_what_is_left_of_the_slots_lifetime() {
        let w = worker(Platform::Dash, WorkerStatus::Starting, 1_000);
        assert_eq!(token_lifetime(&w, Timestamp(1_000)), Some(Second(10_800)));
        assert_eq!(token_lifetime(&w, Timestamp(8_800)), Some(Second(3_000)));
        assert_eq!(token_lifetime(&w, Timestamp(11_799)), Some(Second(1)));
        assert_eq!(token_lifetime(&w, Timestamp(11_800)), None);
        assert_eq!(token_lifetime(&w, Timestamp(20_000)), None);
    }

    #[test]
    fn a_workers_own_maximum_lifetime_is_the_one_used() {
        let mut w = worker(Platform::Dash, WorkerStatus::Starting, 0);
        w.maximum_lifetime = Some(Second(600));
        assert_eq!(token_lifetime(&w, Timestamp(100)), Some(Second(500)));
    }

    #[test]
    fn plain_paths_stay_inside_the_folder() {
        for ok in ["lib.sh", "profiles/h3-h200.profile", "files/nginx.conf"] {
            assert!(is_plain_path(ok), "{ok}");
        }
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../b",
            "a//b",
            "./a",
            "a/.",
            "a\\b",
            "a\nb",
            "a/",
        ] {
            assert!(!is_plain_path(bad), "{bad:?}");
        }
    }

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn a_manifest_is_read_with_or_without_a_sha() {
        let text = format!(
            r#"{{ "files": [
                {{ "path": "lib.sh", "key": "comfyui/setup/dash/lib.sh", "sha256": "{SHA}" }},
                {{ "path": "files/nginx.conf", "key": "comfyui/setup/dash/files/nginx.conf" }}
            ] }}"#
        );
        let m = StartupManifest::parse(&text).unwrap();
        assert_eq!(m.files.len(), 2);
        assert_eq!(m.files[1].sha256, None);
    }

    #[test]
    fn one_bad_entry_refuses_the_whole_manifest() {
        for entry in [
            r#"{ "path": "../x", "key": "k" }"#.to_string(),
            r#"{ "path": "/x", "key": "k" }"#.to_string(),
            r#"{ "path": "x", "key": "" }"#.to_string(),
            r#"{ "path": "x", "key": "k", "sha256": "abc" }"#.to_string(),
            format!(
                r#"{{ "path": "x", "key": "k", "sha256": "{}" }}"#,
                "z".repeat(64)
            ),
        ] {
            let text = format!(r#"{{ "files": [ {{ "path": "ok", "key": "k" }}, {entry} ] }}"#);
            assert!(StartupManifest::parse(&text).is_err(), "{entry}");
        }
        assert!(StartupManifest::parse("not json").is_err());
    }
}

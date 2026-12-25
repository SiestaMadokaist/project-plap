//! What it takes to set up a rented machine (`InitWorkerSvc`): the pure
//! decisions, so the usecase only has to do the I/O in order.

use pkg::{
    auth::claims::{WorkerId, JWT},
    types::{
        strings::URL,
        time::{Second, Timestamp},
    },
};
use serde::{Deserialize, Serialize};

use crate::{
    commands::ssh::SshProvider,
    errors::DomainError,
    worker::{Engine, Worker, WorkerInstanceId, WorkerStatus},
};

/// Where, in the model storage (private), the list of what a dash machine downloads is. Relative to
/// the storage's root (`MODEL_ROOTDIR`), as every path in it is, and as the manifest's keys are. Not a
/// secret and not personal: what is in the bucket is.
pub const MANIFEST_PATH: &str = "setup/dash/manifest.json";

/// Which slot a machine is set up in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitSlot {
    /// the machine already holds this one (`Starting` or `Active`, `instance_id` its own): set it up
    /// again at the **same** generation
    Held(WorkerId),
    /// it holds none: claim this one (`Terminated`) for it
    Free(WorkerId),
}

/// The slot an init uses: the one `vendor` + `instance` holds, else the lowest id free one of
/// `engine`, else `None` (the quota is reached). A machine holding a slot of **another** engine
/// is `Err` with that slot's id: it has to be reset first, or it would run on the wrong limits.
pub fn pick_slot(
    slots: &[Worker],
    engine: Engine,
    vendor: &SshProvider,
    instance: &WorkerInstanceId,
) -> Result<Option<InitSlot>, WorkerId> {
    let held = || {
        slots.iter().filter(|w| {
            w.status != WorkerStatus::Terminated
                && w.vendor.as_ref() == Some(vendor)
                && w.instance_id.as_ref() == Some(instance)
        })
    };
    // a double init can leave two: one of the right engine is used
    if let Some(slot) = held().find(|w| w.engine == engine) {
        return Ok(Some(InitSlot::Held(slot.id.clone())));
    }
    if let Some(slot) = held().next() {
        return Err(slot.id.clone());
    }
    Ok(slots
        .iter()
        .filter(|w| w.engine == engine && w.status == WorkerStatus::Terminated)
        .min_by(|a, b| a.id.0.cmp(&b.id.0))
        .map(|w| InitSlot::Free(w.id.clone())))
}

/// The scripts' profiles (`profiles/<name>.profile`). An enum, so that nothing a caller sends ever
/// becomes part of a shell command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DashProfile {
    #[serde(rename = "h3-rtx6000")]
    H3Rtx6000,
    #[serde(rename = "h3-h200")]
    H3H200,
    #[serde(rename = "anima-4090")]
    Anima4090,
}

impl DashProfile {
    /// The engine its software is for. The caller never says it apart from the profile.
    pub fn engine(&self) -> Engine {
        match self {
            Self::Anima4090 => Engine::Rtx4090,
            Self::H3Rtx6000 => Engine::B6000,
            Self::H3H200 => Engine::H200,
        }
    }

    /// the file under `profiles/`, without `.profile`
    pub fn name(&self) -> &'static str {
        match self {
            Self::H3Rtx6000 => "h3-rtx6000",
            Self::H3H200 => "h3-h200",
            Self::Anima4090 => "anima-4090",
        }
    }
}

/// one word to a shell, whatever it holds
fn shell_quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// The api's own settings for setting a machine up (`START_SH_URL`, `PLAP_API_BASE`). Never from a
/// request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashBootstrap {
    /// where the public `start.sh` is
    pub start_sh_url: URL,
    /// the api the machine's worker calls
    pub api_base: URL,
    /// `PLAP_WS`, the websocket the worker is rung on. `None`: it only polls
    pub ws_url: Option<URL>,
}

/// The one command run on the machine. It must:
/// - read its stdin to the end first (a command that exits before reading it would make the
///   client's write fail, hiding why), then refuse, with exit status [`START_BUSY_EXIT`], when
///   an earlier `start.sh` is still running: it is installing, and a second run would work on its
///   files. The token that came with this one is removed, never kept;
/// - download `start.sh` under another name and **rename** it over the old one: a script bash is
///   still reading is not written into, so a run that began earlier is not broken by a repeat;
/// - then run it with `PLAP_API_BASE`, `PLAP_WS` (if there is one, quoted as the rest) and the
///   profile's name;
/// - hand it this command's **stdin** (a `MachineStart` as JSON): a background job of a
///   non-interactive shell gets `/dev/null` unless it is redirected;
/// - run it under `nohup` with its output in a log, and **return at once**: the request that runs
///   this has well under 30 s, and the install takes far longer;
/// - fail if the download fails.
///
/// The token is never part of the command (`ps` shows those). Stdin goes through a 0600 file that
/// is removed as soon as it is opened, so nothing is left on the disk. The output is in
/// `~/start.log`, appended to (a repeat does not cut a run that is writing to it): what `start.sh`
/// does after this returns is not seen by the api.
///
/// Safe to repeat: a machine that is set up is given the new token, and its worker is restarted
/// with it, without installing again when the files are the same as the last install's
/// (`start.sh` decides, by a fingerprint of the files it downloads).
pub fn start_command(bootstrap: &DashBootstrap, profile: DashProfile) -> String {
    let url = shell_quoted(&bootstrap.start_sh_url.0);
    let api = shell_quoted(&bootstrap.api_base.0);
    let profile = shell_quoted(profile.name());
    let ws = match &bootstrap.ws_url {
        Some(ws) => format!(" PLAP_WS={}", shell_quoted(&ws.0)),
        None => String::new(),
    };
    [
        "set -e".to_string(),
        "umask 077".to_string(),
        "cat > .start-input".to_string(),
        "exec 3< .start-input".to_string(),
        // `start.sh`'s own guard (it is the same pid file), asked here, where the api sees the answer
        format!(
            "if [ -f \"${{APPS:-$HOME/apps}}/.start.pid\" ] && kill -0 \"$(cat \"${{APPS:-$HOME/apps}}/.start.pid\")\" 2>/dev/null; then rm -f .start-input; echo 'start.sh is already running' >&2; exit {START_BUSY_EXIT}; fi"
        ),
        "rm -f .start-input".to_string(),
        // only for that file: what start.sh installs is for the usual readers
        "umask 022".to_string(),
        format!("curl -fsSL --max-time 10 {url} -o start.sh.part"),
        "mv -f start.sh.part start.sh".to_string(),
        format!("PLAP_API_BASE={api}{ws} nohup bash start.sh {profile} <&3 >> start.log 2>&1 &"),
    ]
    .join("\n")
}

/// The exit status of [`start_command`] when an earlier `start.sh` is still installing: nothing was
/// started and nothing was kept. The caller sees a failed command, and the owner asks again later.
pub const START_BUSY_EXIT: u8 = 3;

/// One file the machine downloads, from a presigned url of the private bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupFile {
    /// where the machine saves it, relative to its own folder; never absolute, never with `..`
    pub path: String,
    pub url: String,
    pub sha256: Option<String>,
}

/// What `start.sh` reads on stdin.
///
/// **It holds a token: no `Debug`** (`JWT` prints in full), so it can't reach a log by accident.
#[derive(Clone, Serialize, Deserialize)]
pub struct MachineStart {
    /// the worker's token, for its slot and generation; `worker-external` takes it as `WORKER_TOKEN`
    pub token: JWT,
    /// when the token stops working, unix seconds: the machine's end of life
    pub expires_at: Timestamp,
    pub files: Vec<StartupFile>,
}

/// What a dash instance id may look like: 1 to 64 of letters, digits, `-`, `_`, `.`. It is written
/// to a row and names a file, so it is held to the plainest shape.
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

/// The exit status of [`renew_command`] when the machine has no uploader and no install running:
/// there is nothing to give a token to, and it has to be set up by an init.
pub const RENEW_NOT_SET_UP_EXIT: u8 = 4;

/// The one command a renew runs on the machine. `start.sh` is not involved and nothing is
/// installed. It must:
/// - read the new token from **stdin** (the raw JWT, never part of the command) and replace
///   `${APPS:-$HOME/apps}/.worker-token` with it: 0600 from the start, by rename;
/// - if pm2 has an `uploader` app: restart it (one stopped by a refused token too), and fail
///   unless its process is still alive a few seconds later (`pm2 pid`, not `pm2 describe`, which
///   also succeeds for a stopped app);
/// - else, if `start.sh` is running (`.start.pid`): succeed, the uploader it installs reads the
///   file when it starts;
/// - else exit with [`RENEW_NOT_SET_UP_EXIT`].
///
/// ComfyUI is not touched. The whole command has to fit in the request (under 30 s). It only
/// works for the user the machine was set up as: the file is under that home.
pub fn renew_command() -> String {
    [
        "set -e",
        "apps=\"${APPS:-$HOME/apps}\"",
        "umask 077",
        "mkdir -p \"$apps\"",
        // a name of its own: `start.sh` writes `.worker-token.part`
        "new=\"$apps/.worker-token.renew.$$\"",
        "cat > \"$new\"",
        "if [ ! -s \"$new\" ]; then rm -f \"$new\"; echo 'no token on stdin' >&2; exit 1; fi",
        "mv -f \"$new\" \"$apps/.worker-token\"",
        "umask 022",
        "if command -v pm2 >/dev/null 2>&1 && pm2 describe uploader >/dev/null 2>&1; then",
        "  pm2 restart uploader >/dev/null",
        // one that dies at once is waiting out pm2's restart delay (5 s) by now, with no pid
        "  sleep 3",
        "  pid=\"$(pm2 pid uploader)\"",
        "  case \"$pid\" in ''|0) echo 'the uploader did not stay up' >&2; exit 1 ;; esac",
        "elif [ -f \"$apps/.start.pid\" ] && kill -0 \"$(cat \"$apps/.start.pid\")\" 2>/dev/null; then",
        "  echo 'start.sh is running: its uploader will read the token'",
        "else",
        "  echo 'this machine is not set up: init it' >&2",
        &format!("  exit {RENEW_NOT_SET_UP_EXIT}"),
        "fi",
    ]
    .join("\n")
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
    use crate::worker::{Platform, DASH_VENDOR};

    fn worker(platform: Platform, status: WorkerStatus, spawned_at: i64) -> Worker {
        Worker {
            id: WorkerId("dash1".into()),
            engine: match platform {
                Platform::Local => Engine::Local,
                Platform::Ec2 => Engine::Ec2,
                Platform::Dash | Platform::Ssh => Engine::Rtx4090,
            },
            vendor: (platform == Platform::Dash).then(|| SshProvider(DASH_VENDOR.into())),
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

    fn id(i: &str) -> WorkerInstanceId {
        WorkerInstanceId(i.into())
    }

    #[test]
    fn a_renew_takes_the_token_on_stdin_and_installs_nothing() {
        let command = renew_command();
        assert!(command.contains("cat > \"$new\""));
        assert!(command.contains("pm2 restart uploader"));
        assert!(command.contains(&format!("exit {RENEW_NOT_SET_UP_EXIT}")));
        assert!(!command.contains("start.sh '"));
        assert!(!command.contains("comfyui"));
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

    #[test]
    fn the_start_command_quotes_its_settings_and_holds_no_input() {
        let bootstrap = DashBootstrap {
            start_sh_url: URL("https://files.test/it's/start.sh".into()),
            api_base: URL("https://api.test".into()),
            ws_url: None,
        };
        let command = start_command(&bootstrap, DashProfile::H3H200);
        assert!(command.contains(r"'https://files.test/it'\''s/start.sh'"));
        assert!(
            command.contains("PLAP_API_BASE='https://api.test' nohup bash start.sh 'h3-h200' <&3")
        );
        assert!(command.ends_with('&'));
        assert!(command.find("umask 022") > command.find("cat > .start-input"));
    }

    #[test]
    fn a_repeat_does_not_write_into_what_a_running_install_reads() {
        let bootstrap = DashBootstrap {
            start_sh_url: URL("https://files.test/start.sh".into()),
            api_base: URL("https://api.test".into()),
            ws_url: None,
        };
        let command = start_command(&bootstrap, DashProfile::Anima4090);
        // the input is read before any refusal, and a refusal keeps nothing
        let read = command.find("cat > .start-input").unwrap();
        let busy = command.find(&format!("exit {START_BUSY_EXIT}")).unwrap();
        assert!(read < busy);
        assert!(command[..busy].contains("rm -f .start-input"));
        // the busy check is before anything is downloaded or started
        assert!(busy < command.find("curl").unwrap());
        // renamed over, never downloaded over, and the log is appended to
        assert!(command.contains("-o start.sh.part"));
        assert!(command.contains("mv -f start.sh.part start.sh"));
        assert!(!command.contains("-o start.sh\n"));
        assert!(command.contains(">> start.log 2>&1 &"));
        assert!(!command.contains(" > start.log"));
    }

    fn rented(id: &str, engine: Engine, instance: Option<&str>) -> Worker {
        Worker {
            id: WorkerId(id.into()),
            engine,
            status: match instance {
                Some(_) => WorkerStatus::Active,
                None => WorkerStatus::Terminated,
            },
            vendor: instance.map(|_| SshProvider("rackloom".into())),
            instance_id: instance.map(|i| WorkerInstanceId(i.into())),
            ..worker(Platform::Ssh, WorkerStatus::Terminated, 0)
        }
    }

    fn pick(slots: &[Worker], engine: Engine) -> Result<Option<InitSlot>, WorkerId> {
        pick_slot(
            slots,
            engine,
            &SshProvider("rackloom".into()),
            &WorkerInstanceId("box".into()),
        )
    }

    #[test]
    fn a_machine_keeps_its_slot_else_takes_a_free_one_of_its_engine() {
        let slots = [
            rented("b-2", Engine::B6000, None),
            rented("b-1", Engine::B6000, None),
            rented("r-1", Engine::Rtx4090, Some("box")),
        ];
        assert_eq!(
            pick(&slots, Engine::Rtx4090),
            Ok(Some(InitSlot::Held(WorkerId("r-1".into()))))
        );
        // another engine's slot is not moved off
        assert_eq!(pick(&slots, Engine::B6000), Err(WorkerId("r-1".into())));
        assert_eq!(
            pick(&slots[..2], Engine::B6000),
            Ok(Some(InitSlot::Free(WorkerId("b-1".into()))))
        );
        assert_eq!(pick(&slots[..2], Engine::H200), Ok(None));
    }
}

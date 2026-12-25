use std::{env, path::PathBuf, time::Duration};

use domain::storage::StoragePrefix;
use pkg::{auth::claims::JWT, types::strings::URL, utils::var_or};

/// no `Debug`: it holds the worker token
pub struct ExternalEnv {
    sanity_run: String,
    stable_seconds: String,
    work_poll_seconds: String,

    pub sentry_dsn: Option<String>,
    pub sentry_env: String,

    /// base url of the PLAP api, e.g. `https://api.example.com`
    pub api_base: URL,
    /// `WORKER_TOKEN`: the token of this machine's slot, given to it at startup or spawn
    pub token: JWT,
    /// folder (and its subfolders) to upload new files from
    pub watch_dir: PathBuf,
    /// folder inside the user's storage the files go to
    pub upload_prefix: StoragePrefix,
    /// `PLAP_WS`: the websocket to be rung on. Unset: only the poll
    pub ws_url: Option<URL>,
    /// `COMFY_HOST`: the ComfyUI of this box, which runs the tasks
    pub comfy_host: URL,
    /// `MODELS_DIR`: ComfyUI's `models`. Unset: no work is asked for, only uploads
    pub models_dir: Option<PathBuf>,
}

impl ExternalEnv {
    pub fn from_env() -> Self {
        let base = env::var("PLAP_API_BASE").expect("PLAP_API_BASE must be set");
        Self {
            sanity_run: var_or("SANITY_RUN", "false"),
            stable_seconds: var_or("STABLE_SECONDS", "1"),
            work_poll_seconds: var_or("WORK_POLL_SECONDS", "10"),

            sentry_dsn: env::var("SENTRY_DSN").ok().filter(|s| !s.is_empty()),
            sentry_env: var_or("SENTRY_ENV", "unknown"),

            api_base: URL(base.trim_end_matches('/').into()),
            token: env::var("WORKER_TOKEN")
                .ok()
                .map(|token| token.trim().to_string())
                .filter(|token| !token.is_empty())
                .map(JWT)
                .expect("WORKER_TOKEN must be set"),
            watch_dir: env::var("WATCH_DIR")
                .map(PathBuf::from)
                .expect("WATCH_DIR must be set"),
            upload_prefix: StoragePrefix(var_or("UPLOAD_PREFIX", "outputs")),
            ws_url: env::var("PLAP_WS").ok().filter(|s| !s.is_empty()).map(URL),
            comfy_host: URL(var_or("COMFY_HOST", "http://127.0.0.1:8188")
                .trim_end_matches('/')
                .into()),
            models_dir: env::var("MODELS_DIR")
                .ok()
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
        }
    }

    pub fn sanity_run(&self) -> bool {
        self.sanity_run == "true"
    }

    /// `WORK_POLL_SECONDS` (default 10): how often work is asked for without being rung
    pub fn work_poll(&self) -> Duration {
        let seconds: u64 = self
            .work_poll_seconds
            .parse()
            .expect("WORK_POLL_SECONDS must be an integer");
        assert!(seconds > 0, "WORK_POLL_SECONDS must be above 0");
        Duration::from_secs(seconds)
    }

    /// how long a file must stay unchanged before it is looked into
    pub fn stable(&self) -> Duration {
        let seconds = self
            .stable_seconds
            .parse()
            .expect("STABLE_SECONDS must be an integer");
        Duration::from_secs(seconds)
    }
}

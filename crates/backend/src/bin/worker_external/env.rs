use std::{env, path::PathBuf, time::Duration};

use domain::storage::StoragePrefix;
use pkg::{
    types::{crypto::EthPriv, strings::URL},
    utils::var_or,
};

/// no `Debug`: it holds the wallet key
pub struct ExternalEnv {
    sanity_run: String,
    stable_seconds: String,

    pub sentry_dsn: Option<String>,
    pub sentry_env: String,

    /// base url of the PLAP api, e.g. `https://api.example.com`
    pub api_base: URL,
    /// key of the wallet to log in with; use a throwaway one
    pub wallet_privkey: EthPriv,
    /// folder (and its subfolders) to upload new files from
    pub watch_dir: PathBuf,
    /// folder inside the user's storage the files go to
    pub upload_prefix: StoragePrefix,
}

impl ExternalEnv {
    pub fn from_env() -> Self {
        let base = env::var("PLAP_API_BASE").expect("PLAP_API_BASE must be set");
        Self {
            sanity_run: var_or("SANITY_RUN", "false"),
            stable_seconds: var_or("STABLE_SECONDS", "1"),

            sentry_dsn: env::var("SENTRY_DSN").ok().filter(|s| !s.is_empty()),
            sentry_env: var_or("SENTRY_ENV", "unknown"),

            api_base: URL(base.trim_end_matches('/').into()),
            wallet_privkey: env::var("WALLET_PRIVKEY")
                .map(|key| key.trim().try_into().expect("WALLET_PRIVKEY must be hex"))
                .expect("WALLET_PRIVKEY must be set"),
            watch_dir: env::var("WATCH_DIR")
                .map(PathBuf::from)
                .expect("WATCH_DIR must be set"),
            upload_prefix: StoragePrefix(var_or("UPLOAD_PREFIX", "outputs")),
        }
    }

    pub fn sanity_run(&self) -> bool {
        self.sanity_run == "true"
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

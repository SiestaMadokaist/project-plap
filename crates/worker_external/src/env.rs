use std::{env, path::PathBuf, time::Duration};

use domain::storage::StoragePrefix;
use pkg::types::{crypto::EthPriv, strings::URL};

/// no `Debug`: it holds the wallet key
pub struct Env {
    /// base url of the PLAP api, e.g. `https://api.example.com`
    pub api_base: URL,
    /// folder (and its subfolders) to upload new files from
    pub watch_dir: PathBuf,
    /// key of the wallet to log in with; use a throwaway one
    pub wallet_privkey: EthPriv,
    /// folder inside the user's storage the files go to
    pub upload_prefix: StoragePrefix,
    /// how long a file must stay unchanged before it counts as complete
    pub settle: Duration,
}

impl Env {
    pub fn from_env() -> Self {
        let base = env::var("PLAP_API_BASE").expect("PLAP_API_BASE must be set");
        let privkey = env::var("WALLET_PRIVKEY").expect("WALLET_PRIVKEY must be set");
        let settle: u64 = env::var("SETTLE_SECONDS")
            .ok()
            .map(|s| s.parse().expect("SETTLE_SECONDS must be an integer"))
            .unwrap_or(5);
        Self {
            api_base: URL(base.trim_end_matches('/').into()),
            watch_dir: env::var("WATCH_DIR")
                .map(PathBuf::from)
                .expect("WATCH_DIR must be set"),
            wallet_privkey: privkey
                .trim()
                .try_into()
                .expect("WALLET_PRIVKEY must be hex"),
            upload_prefix: StoragePrefix(
                env::var("UPLOAD_PREFIX").unwrap_or_else(|_| "outputs".into()),
            ),
            settle: Duration::from_secs(settle),
        }
    }
}

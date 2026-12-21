use anyhow::{anyhow, Result};
use pkg::types::crypto::EthPriv;

/// Read from `ENV_PATH` (a gitignored dotenv, e.g. `envs/.env.startup`) or the shell. No `Debug`:
/// it holds a wallet key.
pub struct StartupEnv {
    /// `STARTUP_PRIVKEY`: the key of **your creator wallet**, the one that may start compute. It
    /// stays on the machine this runs on and is never printed, never sent, and never put on the
    /// dash machine: only what it signs is.
    pub privkey: EthPriv,
}

impl StartupEnv {
    /// An error never carries the value: only that it is missing, or not a key.
    pub fn from_env() -> Result<Self> {
        let raw = std::env::var("STARTUP_PRIVKEY").map_err(|_| {
            anyhow!("STARTUP_PRIVKEY is not set (a dotenv named by ENV_PATH, or the shell)")
        })?;
        let privkey = EthPriv::try_from(raw.trim())
            .map_err(|_| anyhow!("STARTUP_PRIVKEY is not a hex private key"))?;
        Ok(Self { privkey })
    }
}

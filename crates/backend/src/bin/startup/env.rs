use pkg::types::crypto::EthPriv;

/// Read from `ENV_PATH` (a gitignored dotenv, e.g. `envs/.env.startup`) or the shell. No `Debug`:
/// it holds a wallet key.
pub struct StartupEnv {
    /// `STARTUP_PRIVKEY`: the key of **your creator wallet**, the one that may start compute. It
    /// stays on the machine this runs on and is never printed, never sent, and never put on the
    /// dash machine: only what it signs is.
    // skeleton: nothing reads it until main is written
    #[allow(dead_code)]
    pub privkey: EthPriv,
}

impl StartupEnv {
    pub fn from_env() -> Self {
        todo!("startup: STARTUP_PRIVKEY, trimmed, hex; panic with a message that does not print it")
    }
}

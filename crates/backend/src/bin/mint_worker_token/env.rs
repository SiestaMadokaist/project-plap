/// Read from `ENV_PATH` (a gitignored dotenv) or the shell. No `Debug`: it holds the api's secret.
///
/// `AUTH_SECRET` also signs **user sessions**: whoever holds it can be anyone. It goes only on a
/// machine already trusted with the AWS keys (the PC that runs `worker-trusted`), never on a
/// spawned box.
pub struct MintEnv {
    /// which `{stage}-workers` table
    // skeleton: nothing reads them until main is written
    #[allow(dead_code)]
    pub stage: String,
    /// the same value as the api's, or the token is refused
    #[allow(dead_code)]
    pub auth_secret: String,
}

impl MintEnv {
    pub fn from_env() -> Self {
        let must = |name: &str| {
            std::env::var(name)
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| panic!("{name} must be set"))
        };
        Self {
            stage: must("STAGE"),
            auth_secret: must("AUTH_SECRET"),
        }
    }
}

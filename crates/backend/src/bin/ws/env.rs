use std::env;

use pkg::{enums::stage::Stage, types::time::Timestamp, utils::var_or};

pub struct WsEnv {
    stage: String,
    sanity_run: String,

    pub sentry_dsn: Option<String>,
    pub sentry_env: String,

    /// the api's `AUTH_SECRET`: the key its session tokens are checked with
    pub auth_secret: String,
    pub auth_min_iat: Timestamp,
}

impl WsEnv {
    pub fn from_env() -> Self {
        Self {
            stage: var_or("STAGE", "production"),
            sanity_run: var_or("SANITY_RUN", "false"),

            sentry_dsn: env::var("SENTRY_DSN").ok().filter(|s| !s.is_empty()),
            sentry_env: var_or("SENTRY_ENV", "unknown"),

            auth_secret: env::var("AUTH_SECRET")
                .ok()
                .filter(|s| !s.is_empty())
                .expect("AUTH_SECRET must be set"),
            auth_min_iat: Timestamp(
                var_or("AUTH_MIN_IAT", "0")
                    .parse()
                    .expect("AUTH_MIN_IAT must be an integer"),
            ),
        }
    }

    pub fn sanity_run(&self) -> bool {
        self.sanity_run == "true"
    }

    pub fn stage(&self) -> Stage {
        self.stage.as_str().into()
    }
}

use std::{env, time::Duration};

use backend::application::usecases::reaper::reap::ReapBudget;
use pkg::{
    enums::stage::Stage,
    types::{
        crypto::{Eth0x, EthPriv},
        strings::URL,
        time::Second,
    },
    utils::var_or,
};

/// Read from the `.env` that is bundled with the binary, like the other bins'.
pub struct ReaperEnv {
    stage: String,
    pub sentry_dsn: Option<String>,
    pub sentry_env: String,
    /// `REAPER_DISCORD_WEBHOOK_URL`
    pub discord_webhook_url: URL,
    /// `REAPER_DISCORD_NAME`: what the messages are sent as
    pub discord_name: String,
    /// `REAPER_CALL_TIMEOUT_SECS`, 10 when unset
    pub call_timeout_secs: u64,
    /// `REAPER_NOTIFY_RESERVE_SECS`: held back from the lambda's deadline for the report and the
    /// sentry flush. There is no total of our own: the lambda's timeout (terraform, 20s) is it.
    pub notify_reserve_secs: u64,
    /// `REAPER_GRACE_SECS`, 300 when unset: how long a slot with no machine, or a machine not yet
    /// listed, is given before it is taken to be dead
    pub grace_secs: u64,
    /// plap-ec2's origin: `EC2_URL`
    pub ec2_url: URL,
    /// The reaper's **own** wallet for plap-ec2 (`REAPER_PRIVKEY` and `REAPER_ADDRESS`), not the
    /// api's: so it can be revoked, or found in a log, on its own. plap-ec2 lets in the address of
    /// any user of the users table with the role `api` or `worker`, so this wallet needs a user row
    /// made by hand with the role `api` (`todos/feats/workers-are-slots.md`, step 2). `Role::Worker` is
    /// being retired from the Rust side, so `api` is the one to use.
    pub ec2_privkey: EthPriv,
    pub ec2_address: Eth0x,
    // + dash's credentials, when its API is known
    pub dash_url: URL,
}

impl ReaperEnv {
    pub fn from_env() -> Self {
        let get = |name: &str| env::var(name).ok().filter(|s| !s.is_empty());
        let must = |name: &str| get(name).unwrap_or_else(|| panic!("{name} must be set"));
        let seconds = |name: &str, default: u64| {
            get(name)
                .map(|v| {
                    v.parse()
                        .unwrap_or_else(|_| panic!("{name} must be a number"))
                })
                .unwrap_or(default)
        };
        Self {
            stage: var_or("STAGE", "production"),
            sentry_dsn: get("SENTRY_DSN"),
            sentry_env: var_or("SENTRY_ENV", "unknown"),
            discord_webhook_url: URL(must("REAPER_DISCORD_WEBHOOK_URL")),
            discord_name: var_or("REAPER_DISCORD_NAME", "plap-reaper"),
            call_timeout_secs: seconds("REAPER_CALL_TIMEOUT_SECS", 10),
            notify_reserve_secs: seconds("REAPER_NOTIFY_RESERVE_SECS", 3),
            grace_secs: seconds("REAPER_GRACE_SECS", 300),
            ec2_url: URL(must("EC2_URL")),
            ec2_privkey: must("REAPER_PRIVKEY")
                .as_str()
                .try_into()
                .expect("REAPER_PRIVKEY must be valid"),
            ec2_address: Eth0x::eth(&must("REAPER_ADDRESS").to_lowercase())
                .expect("REAPER_ADDRESS must be an address"),
            // dash is not run yet
            dash_url: URL(var_or("DASH_URL", "")),
        }
    }

    pub fn stage(&self) -> Stage {
        self.stage.as_str().into()
    }

    pub fn grace(&self) -> Second {
        Second(self.grace_secs as i64)
    }

    pub fn budget(&self) -> ReapBudget {
        ReapBudget {
            per_call: Duration::from_secs(self.call_timeout_secs),
            notify_reserve: Duration::from_secs(self.notify_reserve_secs),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn env(call: u64, reserve: u64) -> ReaperEnv {
        ReaperEnv {
            stage: "development".into(),
            sentry_dsn: None,
            sentry_env: "test".into(),
            discord_webhook_url: URL("https://discord.invalid/hook".into()),
            discord_name: "plap-reaper".into(),
            call_timeout_secs: call,
            notify_reserve_secs: reserve,
            grace_secs: 300,
            ec2_url: URL("https://plap-ec2.invalid".into()),
            ec2_privkey: EthPriv::try_from(
                "0x0123456789012345678901234567890123456789012345678901234567890123",
            )
            .unwrap(),
            ec2_address: Eth0x::eth("0x14791697260E4c9A71f18484C9f997B308e59325").unwrap(),
            dash_url: URL("https://dash.invalid".into()),
        }
    }

    #[test]
    fn the_budget_is_the_call_timeout_and_the_reserve() {
        let b = env(10, 3).budget();
        assert_eq!(b.per_call, Duration::from_secs(10));
        assert_eq!(b.notify_reserve, Duration::from_secs(3));
    }

    #[test]
    fn the_grace_is_in_seconds() {
        assert_eq!(env(1, 0).grace(), Second(300));
    }

    #[test]
    fn the_stage_is_read_from_its_name() {
        assert!(matches!(env(1, 0).stage(), Stage::Development));
    }
}

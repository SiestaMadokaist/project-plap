use domain::{storage::StoragePrefix, storyboard::workflow::WorkflowKind};
use pkg::{
    enums::stage::Stage,
    types::{crypto::EthPriv, strings::URL},
    utils::var_or,
};
use std::{env, path::PathBuf, time::Duration};

/// where to say things to people
pub struct DiscordEnv {
    pub username: String,
    pub webhook_url: URL,
}

/// What a worker does only on the remote GPU box: upload finished outputs through the api, and
/// point the engine's DNS name at the box. No `Debug`: it holds the wallet key.
pub struct RemoteEnv {
    /// base url of the PLAP api
    pub api_base: URL,
    /// base url of plap-ec2
    pub ec2_url: URL,
    /// key of the wallet to sign in to both with: a `worker` user's
    pub wallet_privkey: EthPriv,
    /// ComfyUI's output folder
    pub watch_dir: PathBuf,
    /// folder inside the user's storage the files go to
    pub upload_prefix: StoragePrefix,
    /// how long a file must stay unchanged before it is looked into
    pub stable: Duration,
    /// absent: nobody is told that the box is ready
    pub discord: Option<DiscordEnv>,
    /// how often ComfyUI is looked for until it answers
    pub ready_poll: Duration,
}

impl RemoteEnv {
    /// `None` unless `DATA_TRANSFER=true`: a local worker only runs the queue. A remote one has
    /// to have it all, or it would not start: outputs would pile up unnoticed otherwise.
    fn read(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let get = |name: &str| get(name).filter(|v| !v.is_empty());
        if get("DATA_TRANSFER").as_deref() != Some("true") {
            return None;
        }
        let need = |name: &str| {
            get(name).unwrap_or_else(|| panic!("{name} must be set with DATA_TRANSFER=true"))
        };
        let url = |name: &str| URL(need(name).trim_end_matches('/').into());
        let seconds = get("STABLE_SECONDS")
            .map_or(1, |v| v.parse().expect("STABLE_SECONDS must be an integer"));
        let poll: u64 = get("READY_POLL_SECONDS").map_or(20, |v| {
            v.parse().expect("READY_POLL_SECONDS must be an integer")
        });
        assert!(poll > 0, "READY_POLL_SECONDS must be above 0");
        Some(Self {
            ready_poll: Duration::from_secs(poll),
            discord: get("DISCORD_WEBHOOK_URL").map(|webhook| DiscordEnv {
                username: get("DISCORD_USERNAME").unwrap_or("worker-trusted".into()),
                webhook_url: URL(webhook),
            }),
            api_base: url("PLAP_API_BASE"),
            ec2_url: url("EC2_URL"),
            wallet_privkey: need("WALLET_PRIVKEY")
                .trim()
                .try_into()
                .expect("WALLET_PRIVKEY must be hex"),
            watch_dir: PathBuf::from(need("WATCH_DIR")),
            upload_prefix: StoragePrefix(get("UPLOAD_PREFIX").unwrap_or("outputs".into())),
            stable: Duration::from_secs(seconds),
        })
    }
}

pub struct DiffusionEnv {
    stage: String,
    civitai_host: String,
    sanity_run: String,

    pub sentry_dsn: Option<String>,
    pub sentry_env: String,

    pub max_data_transfer: i64,
    // pub aws_region: String,
    pub civitai_apikey: String,
    pub workdir: StoragePrefix,

    pub model_region: String,
    pub model_bucket: String,
    pub model_rootdir: StoragePrefix,

    /// ComfyUI server text to image prompts go to, e.g. `http://gpu.example:8188`
    pub t2i_host: URL,
    /// ComfyUI server image to video prompts go to; the same as `t2i_host` on a box that does both
    pub i2v_host: URL,

    pub remote: Option<RemoteEnv>,
}
const DEFAULT_MAX_DATA_TRANSFER_BYTES: i64 = 30 * 1024 * 1024 * 1024;

impl DiffusionEnv {
    pub fn from_env() -> Self {
        Self {
            stage: var_or("STAGE", "production"),
            sanity_run: var_or("SANITY_RUN", "false"),

            sentry_dsn: env::var("SENTRY_DSN").ok().filter(|s| !s.is_empty()),
            sentry_env: var_or("SENTRY_ENV", "unknown"),

            civitai_apikey: env::var("CIVITAI_APIKEY").expect("CIVITAI_APIKEY must be set"),
            civitai_host: env::var("CIVITAI_HOST").expect("CIVITAI_HOST must be set"),
            workdir: env::var("WORKDIR")
                .map(StoragePrefix)
                .expect("WORKDIR must be set"),

            max_data_transfer: env::var("MAX_DATA_TRANSFER")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(DEFAULT_MAX_DATA_TRANSFER_BYTES),
            // aws_region: var_or("AWS_REGION", "us-east-1"),
            model_region: env::var("MODEL_REGION").expect("MODEL REGION must not be empty"),
            model_bucket: env::var("MODEL_BUCKET").expect("MODEL BUCKET must not be empty"),
            model_rootdir: env::var("MODEL_ROOTDIR")
                .map(StoragePrefix)
                .expect("MODEL_ROOTDIR must be set"),

            t2i_host: env::var("T2I_HOST").map(URL).expect("T2I_HOST must be set"),
            i2v_host: env::var("I2V_HOST").map(URL).expect("I2V_HOST must be set"),

            remote: RemoteEnv::read(|name| env::var(name).ok()),
        }
    }

    pub fn sanity_run(&self) -> bool {
        self.sanity_run == "true"
    }

    pub fn civitai_host(&self) -> URL {
        URL(self.civitai_host.clone())
    }

    /// the server that runs the workflows of `kind`
    pub fn host(&self, kind: WorkflowKind) -> &URL {
        match kind {
            WorkflowKind::T2i => &self.t2i_host,
            WorkflowKind::I2v => &self.i2v_host,
        }
    }

    pub fn stage(&self) -> Stage {
        self.stage.as_str().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";

    const ALL: [(&str, &str); 5] = [
        ("DATA_TRANSFER", "true"),
        ("PLAP_API_BASE", "https://api.test/"),
        ("EC2_URL", "https://ec2.test/"),
        ("WALLET_PRIVKEY", KEY),
        ("WATCH_DIR", "/out"),
    ];

    fn read(vars: &[(&str, &str)]) -> Option<RemoteEnv> {
        RemoteEnv::read(|name| {
            let found = vars.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn a_local_worker_neither_uploads_nor_touches_the_dns_name() {
        assert!(read(&[]).is_none());
        // even with everything else set
        assert!(read(&ALL[1..]).is_none());
        let off: Vec<_> = [("DATA_TRANSFER", "false")]
            .into_iter()
            .chain(ALL)
            .collect();
        assert!(read(&off).is_none());
    }

    #[test]
    fn a_remote_worker_does_both() {
        let remote = read(&ALL).expect("remote");
        assert_eq!(remote.api_base.0, "https://api.test");
        assert_eq!(remote.ec2_url.0, "https://ec2.test");
        assert_eq!(remote.watch_dir, PathBuf::from("/out"));
        assert_eq!(remote.upload_prefix.0, "outputs");
        assert_eq!(remote.stable, Duration::from_secs(1));
        assert_eq!(remote.ready_poll, Duration::from_secs(20));
        assert!(remote.discord.is_none());
    }

    #[test]
    fn the_ready_message_is_set_up_by_its_webhook() {
        let more = [
            ("DISCORD_WEBHOOK_URL", "https://discord.test/hook"),
            ("READY_POLL_SECONDS", "5"),
        ];
        let remote = read(&[&ALL[..], &more].concat()).expect("remote");
        assert_eq!(remote.ready_poll, Duration::from_secs(5));
        assert_eq!(remote.discord.expect("on").username, "worker-trusted");
    }

    #[test]
    #[should_panic(expected = "WATCH_DIR must be set")]
    fn a_remote_worker_missing_a_setting_does_not_start() {
        read(&ALL[..4]);
    }
}

use backend::infras::cost_explorer::BillingEnv;
use domain::worker::startup::DashBootstrap;
use domain::{
    commands::compute::{ComputeRegion, GpuPreset, LaunchTemplate},
    storage::StoragePrefix,
};
use pkg::{
    enums::stage::Stage,
    types::{
        crypto::{Eth0x, EthPriv},
        strings::URL,
        time::{Second, Timestamp},
    },
    utils::{var_or, var_second},
};
use std::env;

/// How the api calls plap-ec2: it is a user there, with the role `api`, and signs every request.
#[derive(Debug)]
pub struct Ec2Env {
    /// where plap-ec2 is, an origin: `https://plap-ec2.example.com`
    pub url: URL,
    /// the api's own wallet: not `AUTH_PRIVKEY`, which only signs login challenges
    pub privkey: EthPriv,
    /// the address of that wallet, lowercase: the `address` of the api's row in the users table
    pub address: Eth0x,
}

#[derive(Debug)]
pub struct ApiEnv {
    stage: String,
    sanity_run: String,
    is_lambda: String,

    /// `host:port` the HTTP server binds to (ignored on lambda).
    pub bind_addr: String,
    /// Allowed browser origin for CORS (the frontend). Unset = any origin (local dev).
    pub cors_origin: Option<String>,

    pub sentry_dsn: Option<String>,
    pub sentry_env: String,

    pub discord_username: String,
    pub discord_webhook_url: URL,

    pub auth_secret: String,
    pub auth_privkey: EthPriv,
    pub auth_challenge_ttl: Second,
    pub auth_session_ttl: Second,
    pub auth_clock_skew: Second,
    pub auth_min_iat: Timestamp,

    pub output_region: String,
    pub output_bucket: String,
    pub output_rootdir: StoragePrefix,

    /// the language models' system prompts (infras/storage/prompts.rs)
    pub prompts_region: ComputeRegion,
    pub prompts_bucket: String,
    pub prompts_rootdir: StoragePrefix,
    pub model_region: String,
    pub model_bucket: String,
    pub model_rootdir: StoragePrefix,

    /// where the private keys for `/hq/compute/ssh/init` are, as `<WORKER_ROOTDIR>sshkey/<provider>`.
    /// The model bucket, but a root that is not under `MODEL_ROOTDIR`: no endpoint that reads or
    /// presigns a model path can reach it.
    pub worker_region: ComputeRegion,
    pub worker_bucket: String,
    pub worker_rootdir: StoragePrefix,

    pub template_region: ComputeRegion,
    pub template_bucket: String,
    pub template_rootdir: StoragePrefix,

    /// Where the users' Ollama recipes are: the model bucket for now, but a root that is not under
    /// `MODEL_ROOTDIR`.
    pub recipe_region: ComputeRegion,
    pub recipe_bucket: String,
    pub recipe_rootdir: StoragePrefix,

    /// Secret the output attribution macs are made with. Only the api holds it.
    pub user_salt: String,

    /// ComfyUI server i2v prompts are sent to directly, e.g. `http://gpu.example:8188`
    pub i2v_host: URL,

    /// What `/hq/compute/spawn` launches from: `GPU_LAUNCH_TEMPLATE` (with `GPU_LAUNCH_VERSION`),
    /// `GPU_IMAGE_ID`, or both. A caller never picks these. Empty = not set up (spawn is refused).
    pub gpu: GpuPreset,

    /// plap-ec2, the control plane of the GPU instances. `EC2_URL`, `API_PRIVKEY` and `API_ADDRESS`
    /// go together; none of them set = no control plane (every compute call is refused).
    pub ec2: Option<Ec2Env>,

    /// Unset: dash calls are refused.
    pub dash: Option<DashEnv>,

    /// Unset: a worker asking for a download gets an error.
    pub civitai: Option<CivitaiEnv>,

    /// API Gateway's connection management url for the websocket; unset = nothing is pushed.
    pub ws_management_endpoint: Option<URL>,

    /// Ollama chat endpoint, e.g. `http://localhost:11434/api/chat`
    pub refiner_url: URL,
    pub refiner_model: String,

    /// The owner's monthly bill: `BILLING_REGION`, `BILLING_BUCKET`, `BILLING_ROOTDIR`,
    /// `BILLING_TAX_PERCENT`, and optionally `BILLING_RATE_PAIR`. Read (and so checked) here, which
    /// runs in `SANITY_RUN`: a wrong one stops the deploy and not the first dashboard open.
    pub billing: BillingEnv,
}

/// What the api asks civitai with: `CIVITAI_HOST` and `CIVITAI_APIKEY`. No `Debug` derive: the key
/// stays out of a print.
pub struct CivitaiEnv {
    pub host: URL,
    pub api_key: String,
}

impl std::fmt::Debug for CivitaiEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CivitaiEnv")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

/// Both or neither.
fn civitai_from_env() -> Option<CivitaiEnv> {
    let get = |name: &str| env::var(name).ok().filter(|s| !s.is_empty());
    match (get("CIVITAI_HOST"), get("CIVITAI_APIKEY")) {
        (None, None) => None,
        (Some(host), Some(api_key)) => Some(CivitaiEnv {
            host: URL(host),
            api_key,
        }),
        _ => panic!("CIVITAI_HOST and CIVITAI_APIKEY must be set together"),
    }
}

/// What setting up a dash machine needs.
pub struct DashEnv {
    /// dash's api, with its version: `DASH_BASE_URL`
    pub base_url: URL,
    /// `DASH_API_KEY`. It can read every machine's password
    pub api_key: String,
    /// `START_SH_URL` (where the public `start.sh` is) and `PLAP_API_BASE` (this api, as the
    /// machine reaches it)
    pub bootstrap: DashBootstrap,
}

/// All four or none, as `ec2_from_env`: a half set up one stops at start.
fn dash_from_env() -> Option<DashEnv> {
    let get = |name: &str| env::var(name).ok().filter(|s| !s.is_empty());
    let (base, key) = (get("DASH_BASE_URL"), get("DASH_API_KEY"));
    let (start, api) = (get("START_SH_URL"), get("PLAP_API_BASE"));
    // PLAP_API_BASE alone is not asking for dash
    if base.is_none() && key.is_none() && start.is_none() {
        return None;
    }
    let (Some(base), Some(api_key), Some(start), Some(api)) = (base, key, start, api) else {
        panic!("DASH_BASE_URL, DASH_API_KEY, START_SH_URL and PLAP_API_BASE must be set together");
    };
    let url = |name: &str, value: String| {
        assert!(value.starts_with("https://"), "{name} must be https");
        URL(value.trim_end_matches('/').into())
    };
    Some(DashEnv {
        base_url: url("DASH_BASE_URL", base),
        api_key,
        bootstrap: DashBootstrap {
            start_sh_url: url("START_SH_URL", start),
            api_base: url("PLAP_API_BASE", api),
            ws_url: get("PLAP_WS").map(|value| {
                assert!(value.starts_with("wss://"), "PLAP_WS must be wss");
                URL(value.trim_end_matches('/').into())
            }),
        },
    })
}

/// not derived: the key stays out of a print
impl std::fmt::Debug for DashEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DashEnv")
            .field("base_url", &self.base_url)
            .field("bootstrap", &self.bootstrap)
            .finish_non_exhaustive()
    }
}

/// `GPU_LAUNCH_TEMPLATE`, `GPU_LAUNCH_VERSION` and `GPU_IMAGE_ID`; each may be left empty.
fn gpu_from_env() -> GpuPreset {
    let get = |name: &str| env::var(name).ok().filter(|s| !s.is_empty());
    GpuPreset {
        image_id: get("GPU_IMAGE_ID"),
        launch_template: get("GPU_LAUNCH_TEMPLATE").map(|id| LaunchTemplate {
            id,
            version: get("GPU_LAUNCH_VERSION"),
        }),
    }
}

/// `EC2_URL`, `API_PRIVKEY` and `API_ADDRESS`: all of them or none. One without the others is a
/// mistake, and it is better to stop at start than to find it at the first compute call.
fn ec2_from_env() -> Option<Ec2Env> {
    let get = |name: &str| env::var(name).ok().filter(|s| !s.is_empty());
    let (url, privkey, address) = (get("EC2_URL"), get("API_PRIVKEY"), get("API_ADDRESS"));
    if url.is_none() && privkey.is_none() && address.is_none() {
        return None;
    }
    let (Some(url), Some(privkey), Some(address)) = (url, privkey, address) else {
        panic!("EC2_URL, API_PRIVKEY and API_ADDRESS must be set together");
    };
    Some(Ec2Env {
        url: URL(url),
        privkey: privkey
            .as_str()
            .try_into()
            .expect("API_PRIVKEY must be valid"),
        address: Eth0x::eth(&address.to_lowercase()).expect("API_ADDRESS must be an address"),
    })
}

impl ApiEnv {
    pub fn from_env() -> Self {
        Self {
            sanity_run: var_or("SANITY_RUN", "false"),
            is_lambda: var_or("IS_LAMBDA", "false"),
            stage: env::var("STAGE").expect("stage must be set"),

            bind_addr: var_or("BIND_ADDR", "0.0.0.0:3000"),
            cors_origin: env::var("CORS_ORIGIN").ok().filter(|s| !s.is_empty()),

            sentry_dsn: env::var("SENTRY_DSN").ok().filter(|s| !s.is_empty()),
            sentry_env: var_or("SENTRY_ENV", "unknown"),
            discord_username: var_or("DISCORD_USERNAME", "lambda-api"),
            discord_webhook_url: env::var("DISCORD_WEBHOOK_URL")
                .map(URL)
                .expect("DISCORD_WEBHOOK_URL must be set"),

            auth_secret: env::var("AUTH_SECRET").expect("AUTH_SECRET must be set"),
            auth_privkey: env::var("AUTH_PRIVKEY")
                .map(|x| x.as_str().try_into().expect("AUTH PRIVKEY must be valid"))
                .expect("AUTH_PRIVKEY must be set"),
            auth_challenge_ttl: var_second("AUTH_CHALLENGE_TTL"),
            auth_session_ttl: var_second("AUTH_SESSION_TTL"),
            auth_clock_skew: var_second("AUTH_CLOCK_SKEW"),
            auth_min_iat: Timestamp(
                var_or("AUTH_MIN_IAT", "0")
                    .parse()
                    .expect("AUTH_MIN_IAT must be an integer"),
            ),
            template_region: env::var("TEMPLATE_REGION")
                .and_then(ComputeRegion::from_env)
                .expect("TEMPLATE_REGION must be set"),
            template_bucket: env::var("TEMPLATE_BUCKET").expect("TEMPLATE_BUCKET must be set"),
            template_rootdir: env::var("TEMPLATE_ROOTDIR")
                .map(StoragePrefix)
                .expect("TEMPLATE_ROOTDIR must be set"),

            recipe_region: env::var("RECIPE_REGION")
                .and_then(ComputeRegion::from_env)
                .expect("RECIPE_REGION must be set"),
            recipe_bucket: env::var("RECIPE_BUCKET").expect("RECIPE_BUCKET must be set"),
            recipe_rootdir: env::var("RECIPE_ROOTDIR")
                .map(StoragePrefix)
                .expect("RECIPE_ROOTDIR must be set"),

            prompts_region: env::var("PROMPTS_REGION")
                .and_then(ComputeRegion::from_env)
                .expect("PROMPTS_REGION must be set"),
            prompts_bucket: env::var("PROMPTS_BUCKET").expect("PROMPTS_BUCKET must be set"),
            prompts_rootdir: env::var("PROMPTS_ROOTDIR")
                .map(StoragePrefix)
                .expect("PROMPTS_ROOTDIR must be set"),

            output_region: var_or("OUTPUT_REGION", "ap-southeast-1"),
            output_bucket: env::var("OUTPUT_BUCKET").expect("OUTPUT_BUCKET must be set"),
            output_rootdir: env::var("OUTPUT_ROOTDIR")
                .map(StoragePrefix)
                .expect("OUTPUT_ROOTDIR must be set"),

            model_region: env::var("MODEL_REGION").expect("MODEL_REGION must be set"),
            model_bucket: env::var("MODEL_BUCKET").expect("MODEL_BUCKET must be set"),
            model_rootdir: env::var("MODEL_ROOTDIR")
                .map(StoragePrefix)
                .expect("MODEL_ROOTDIR must be set"),

            worker_region: env::var("WORKER_REGION")
                .and_then(ComputeRegion::from_env)
                .expect("WORKER_REGION must be set"),
            worker_bucket: env::var("WORKER_BUCKET").expect("WORKER_BUCKET must be set"),
            worker_rootdir: env::var("WORKER_ROOTDIR")
                .map(StoragePrefix)
                .expect("WORKER_ROOTDIR must be set"),

            user_salt: env::var("USER_SALT").expect("USER_SALT must be set"),
            i2v_host: env::var("I2V_HOST").map(URL).expect("I2V_HOST must be set"),

            gpu: gpu_from_env(),
            ec2: ec2_from_env(),
            dash: dash_from_env(),
            civitai: civitai_from_env(),

            ws_management_endpoint: env::var("WS_MANAGEMENT_ENDPOINT")
                .ok()
                .filter(|s| !s.is_empty())
                .map(URL),

            refiner_url: env::var("REFINER_URL")
                .map(URL)
                .expect("REFINER_URL must be set"),
            refiner_model: env::var("REFINER_MODEL").expect("REFINER_MODEL must be set"),

            billing: BillingEnv::from_vars(
                env::var("BILLING_REGION").ok(),
                env::var("BILLING_BUCKET").ok(),
                env::var("BILLING_ROOTDIR").ok(),
                env::var("BILLING_TAX_PERCENT").ok(),
                env::var("BILLING_RATE_PAIR").ok().filter(|s| !s.is_empty()),
            ),
        }
    }

    pub fn sanity_run(&self) -> bool {
        self.sanity_run == "true"
    }

    /// serve api gateway events through the lambda runtime, instead of a TCP port.
    pub fn is_lambda(&self) -> bool {
        self.is_lambda == "true"
    }

    pub fn stage(&self) -> Stage {
        self.stage.as_str().into()
    }
}

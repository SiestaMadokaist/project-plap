use domain::storage::StoragePrefix;
use pkg::{enums::stage::Stage, types::strings::URL, utils::var_or};
use std::env;

pub struct DiffusionEnv {
    stage: String,
    civitai_host: String,
    sanity_run: String,

    pub sentry_dsn: Option<String>,
    pub sentry_env: String,

    pub max_data_transfer: i64,
    // pub aws_region: String,
    pub discord_username: String,
    pub discord_webhook_url: URL,

    pub civitai_apikey: String,
    pub workdir: StoragePrefix,

    pub model_region: String,
    pub model_bucket: String,
    pub model_rootdir: StoragePrefix,

    pub inference_host: URL,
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
            discord_username: var_or("DISCORD_USERNAME", "worker-trusted"),
            discord_webhook_url: env::var("DISCORD_WEBHOOK_URL")
                .map(URL)
                .expect("DISCORD_WEBHOOK_URL must be set"),

            model_region: env::var("MODEL_REGION").expect("MODEL REGION must not be empty"),
            model_bucket: env::var("MODEL_BUCKET").expect("MODEL BUCKET must not be empty"),
            model_rootdir: env::var("MODEL_ROOTDIR")
                .map(StoragePrefix)
                .expect("MODEL_ROOTDIR must be set"),

            inference_host: env::var("INFERENCE_HOST")
                .map(URL)
                .expect("INFERENCE_HOST must be set"),
        }
    }

    pub fn sanity_run(&self) -> bool {
        self.sanity_run == "true"
    }

    pub fn civitai_host(&self) -> URL {
        URL(self.civitai_host.clone())
    }

    pub fn stage(&self) -> Stage {
        self.stage.as_str().into()
    }
}

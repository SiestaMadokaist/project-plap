use std::{sync::Arc, time::Duration};

use crate::env::ApiEnv;
use aws_config::SdkConfig;
use backend::infras::{ec2::PlapEc2, push::ApiGatewayPush};
use backend::{
    application::{
        ports::clients::{
            container::{
                HasAttributionSigner, HasAuthValidator, HasCompute, HasCostClient, HasDash,
                HasDashBootstrap, HasDiffusion, HasGpuPreset, HasModelCatalog, HasModelResolver,
                HasModelStorage, HasNotification, HasOutputStorage, HasPush, HasRateClient,
                HasRefiner, HasRemoteShell, HasSshKeys, HasWorkerTokenIssuer,
                HasWorkerTokenValidator,
            },
            diffusions::DiffusionClient,
        },
        usecases::{
            hq::workflows::cache::{HasWorkflowCache, WorkflowCache},
            translations::traits::ClientCtx,
        },
    },
    infras::{
        attribution::HmacAttribution,
        authorizer::{client::EthAuth, worker_token::WorkerJwt},
        civitai::client::CivitaiAPI,
        cost_explorer::AwsCostExplorer,
        dash::DashHttp,
        diffusions::comfyui::ComfyUI,
        http::internal_builder,
        indodax::IndodaxRates,
        notifications::discord::Discord,
        refiners::ollama::OllamaRefiner,
        ssh::RusshShell,
        ssh_keys::S3SshKeys,
        storage::{prompts::StoredPrompts, s3::S3Storage},
    },
};
use domain::storyboard::workflow::WorkflowKind;
use domain::{ctx, storage::StoragePrefix, worker::startup::DashBootstrap};
use pkg::types::{strings::URL, unit::Percent};
use reqwest::header::{HeaderMap, HeaderValue};

#[derive(Debug)]
struct StaticClients {
    output_storage: S3Storage,
    model_storage: S3Storage,
    authorizer: EthAuth,
    worker_tokens: WorkerJwt,
    refiner: OllamaRefiner<StoredPrompts<S3Storage>>,
    attribution: HmacAttribution,
    push: ApiGatewayPush,
    compute: PlapEc2,
    workflows: WorkflowCache,
    dash: DashHttp,
    shell: RusshShell,
    ssh_keys: S3SshKeys<S3Storage>,
    dash_bootstrap: DashBootstrap,
    civitai: CivitaiAPI,
    cost: AwsCostExplorer,
    rate: IndodaxRates,
}

pub struct ApiClients<'a, C: ClientCtx> {
    ctx: &'a C,
    env: &'a ApiEnv,
    config: &'a SdkConfig,
    statics: Arc<StaticClients>,
}

const DASH_TIMEOUT: Duration = Duration::from_secs(5);
/// a resolve is two calls, and both must fit under the api lambda's 29 s
const CIVITAI_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_SIZE: i64 = 100 * 1024 * 1024;
/// sending an i2v prompt includes moving its input image
const I2V_TIMEOUT: Duration = Duration::from_secs(60);
/// under the api lambda's own timeout (10s): a launch takes a few seconds
const COMPUTE_TIMEOUT: Duration = Duration::from_secs(9);
/// generous: a local model may have to be loaded before it can answer
const REFINER_TIMEOUT: Duration = Duration::from_secs(120);
/// Indodax's public ticker is one small answer; it is only worth waiting for briefly, since the
/// bill goes on without a rate
const RATE_TIMEOUT: Duration = Duration::from_secs(5);
const INDODAX: &str = "https://indodax.com";

impl StaticClients {
    pub fn arc(env: &ApiEnv, config: &SdkConfig) -> Arc<Self> {
        Arc::new(Self::new(env, config))
    }

    pub fn new(env: &ApiEnv, config: &SdkConfig) -> Self {
        Self {
            workflows: WorkflowCache::default(),
            dash: match &env.dash {
                Some(dash) => DashHttp::new(
                    reqwest::Client::builder()
                        .timeout(DASH_TIMEOUT)
                        .build()
                        .expect("build dash http client cannot fail"),
                    dash.base_url.clone(),
                    dash.api_key.clone(),
                ),
                None => DashHttp::disabled(),
            },
            civitai: civitai_api(env),
            shell: RusshShell::default(),
            ssh_keys: S3SshKeys::new(S3Storage::new(
                config.clone(),
                env.worker_region,
                env.worker_bucket.clone(),
                env.worker_rootdir.clone(),
                "/tmp/".into(),
                MAX_SIZE,
                // only read from
                None,
            )),
            dash_bootstrap: match &env.dash {
                Some(dash) => dash.bootstrap.clone(),
                // never read: the disabled client refuses first
                None => DashBootstrap {
                    start_sh_url: URL(String::new()),
                    api_base: URL(String::new()),
                    ws_url: None,
                },
            },
            output_storage: S3Storage::new(
                config.clone(),
                env.output_region
                    .as_str()
                    .try_into()
                    .expect("env.output_region must be a valid region"),
                env.output_bucket.clone(),
                env.output_rootdir.clone(),
                "/tmp/".into(),
                MAX_SIZE,
                // uploads signed through this storage are public
                Some(aws_sdk_s3::types::ObjectCannedAcl::PublicRead),
            ),
            model_storage: model_storage(env, config),
            authorizer: EthAuth::new(
                env.auth_secret.clone(),
                env.auth_privkey.clone(),
                env.auth_challenge_ttl,
                env.auth_session_ttl,
                env.auth_clock_skew,
                env.auth_min_iat,
            )
            .expect("AUTH_PRIVKEY must be a valid secp256k1 scalar"),
            // same secret as the sessions: the two kinds of token stay apart by their claims
            worker_tokens: WorkerJwt::new(env.auth_secret.clone()),
            attribution: HmacAttribution::new(&env.user_salt).expect("USER_SALT is not usable"),
            push: ApiGatewayPush::new(config, env.ws_management_endpoint.as_ref()),
            compute: match &env.ec2 {
                Some(ec2) => PlapEc2::new(
                    reqwest::Client::builder()
                        .timeout(COMPUTE_TIMEOUT)
                        .build()
                        .expect("build compute http client cannot fail"),
                    &ec2.url,
                    &ec2.privkey,
                    &ec2.address,
                )
                .expect("EC2_URL, API_PRIVKEY and API_ADDRESS must agree"),
                None => PlapEc2::disabled(),
            },
            refiner: OllamaRefiner::new(
                reqwest::Client::builder()
                    .timeout(REFINER_TIMEOUT)
                    .build()
                    .expect("build refiner http client cannot fail"),
                env.refiner_url.clone(),
                env.refiner_model.clone(),
                StoredPrompts::new(S3Storage::new(
                    config.clone(),
                    env.prompts_region,
                    env.prompts_bucket.clone(),
                    env.prompts_rootdir.clone(),
                    "/tmp/".into(),
                    MAX_SIZE,
                    None,
                )),
            ),
            // Cost Explorer is only in `BILLING_REGION` (us-east-1, checked when the env is read)
            cost: AwsCostExplorer::new(aws_sdk_costexplorer::Client::new(
                &config
                    .to_builder()
                    .region(aws_config::Region::new(env.billing.region.clone()))
                    .build(),
            )),
            rate: IndodaxRates::new(
                reqwest::Client::builder()
                    .timeout(RATE_TIMEOUT)
                    .build()
                    .expect("build rate http client cannot fail"),
                URL(INDODAX.to_string()),
                env.billing.rate_pair.clone(),
            ),
        }
    }
}

/// where the models and workflows are
fn model_storage(env: &ApiEnv, config: &SdkConfig) -> S3Storage {
    S3Storage::new(
        config.clone(),
        env.model_region
            .as_str()
            .try_into()
            .expect("env.model_region must be a valid region"),
        env.model_bucket.clone(),
        env.model_rootdir.clone(),
        "/tmp/".into(),
        MAX_SIZE,
        None,
    )
}

/// With no civitai set up the host is empty, so every call fails. The api never downloads: the
/// workdir is unused.
fn civitai_api(env: &ApiEnv) -> CivitaiAPI {
    let mut headers = HeaderMap::new();
    if let Some(civitai) = &env.civitai {
        let mut bearer = HeaderValue::from_str(&format!("Bearer {}", civitai.api_key))
            .expect("CIVITAI_APIKEY must be a valid header value");
        bearer.set_sensitive(true);
        headers.insert(reqwest::header::AUTHORIZATION, bearer);
    }
    let client = reqwest::Client::builder()
        .timeout(CIVITAI_TIMEOUT)
        .default_headers(headers)
        .build()
        .expect("build civitai http client cannot fail");
    let host = env.civitai.as_ref().map(|civitai| civitai.host.clone());
    CivitaiAPI::new(
        client,
        host.unwrap_or_else(|| URL(String::new())),
        StoragePrefix(String::new()),
    )
}

impl<A: ClientCtx> HasModelCatalog for ApiClients<'_, A> {
    type Catalog = CivitaiAPI;
    fn model_catalog(&self) -> &Self::Catalog {
        &self.statics.civitai
    }
}

impl<A: ClientCtx> HasModelResolver for ApiClients<'_, A> {
    type Resolver = CivitaiAPI;
    fn model_resolver(&self) -> &Self::Resolver {
        &self.statics.civitai
    }
}

impl<A: ClientCtx> ApiClients<'_, A> {
    /// `BILLING_TAX_PERCENT`
    pub fn billing_tax(&self) -> Percent {
        self.env.billing.tax
    }
}

impl<A: ClientCtx> HasCostClient for ApiClients<'_, A> {
    type Cost = AwsCostExplorer;
    fn cost_client(&self) -> &Self::Cost {
        &self.statics.cost
    }
}

impl<A: ClientCtx> HasRateClient for ApiClients<'_, A> {
    type Rate = IndodaxRates;
    fn rate_client(&self) -> &Self::Rate {
        &self.statics.rate
    }
}

impl<'a> ApiClients<'a, ()> {
    pub fn arc(env: &'a ApiEnv, config: &'a SdkConfig) -> Arc<Self> {
        Arc::new(Self::new(env, config))
    }
    pub fn new(env: &'a ApiEnv, config: &'a SdkConfig) -> Self {
        let statics = StaticClients::arc(env, config);
        Self {
            ctx: &(),
            env,
            config,
            statics,
        }
    }
}

impl<'a> ApiClients<'a, ()> {
    pub fn start(&self, ctx: &'a ctx::Context) -> ApiClients<'a, ctx::Context> {
        ApiClients {
            ctx,
            env: self.env,
            config: self.config,
            statics: self.statics.clone(),
        }
    }
}

impl<'a> HasNotification for ApiClients<'a, ctx::Context> {
    type Notification = Discord;
    fn notification(&self) -> Self::Notification {
        let header = HeaderMap::default();
        let builder = internal_builder(self.ctx, header);
        let client = builder.build().expect("build notification cannot fail");
        Discord::new(
            client,
            self.env.discord_username.clone(),
            self.env.discord_webhook_url.clone(),
        )
    }
}

/// The only diffusion server the api talks to is the one for i2v, whatever the kind.
impl HasDiffusion for ApiClients<'_, ctx::Context> {
    fn diffusion(&self, _: WorkflowKind) -> Box<dyn DiffusionClient> {
        let builder = internal_builder(self.ctx, HeaderMap::new()).timeout(I2V_TIMEOUT);
        let client = builder.build().expect("client build must not fail");
        Box::new(ComfyUI::new(client, self.env.i2v_host.clone()))
    }
}

impl<A: ClientCtx> HasOutputStorage for ApiClients<'_, A> {
    type OutputStorage = S3Storage;
    fn output_storage(&self) -> &Self::OutputStorage {
        &self.statics.output_storage
    }
}

impl<A: ClientCtx> HasModelStorage for ApiClients<'_, A> {
    type ModelStorage = S3Storage;
    fn model_storage(&self) -> &Self::ModelStorage {
        &self.statics.model_storage
    }
}

impl<A: ClientCtx> HasWorkflowCache for ApiClients<'_, A> {
    fn workflow_cache(&self) -> &WorkflowCache {
        &self.statics.workflows
    }
}

impl<A: ClientCtx> HasRefiner for ApiClients<'_, A> {
    type Refiner = OllamaRefiner<StoredPrompts<S3Storage>>;
    fn refiner(&self) -> &Self::Refiner {
        &self.statics.refiner
    }
}

impl<A: ClientCtx> HasAttributionSigner for ApiClients<'_, A> {
    type Signer = HmacAttribution;
    fn attribution_signer(&self) -> &Self::Signer {
        &self.statics.attribution
    }
}

impl<A: ClientCtx> HasCompute for ApiClients<'_, A> {
    type Compute = PlapEc2;
    fn compute(&self) -> &Self::Compute {
        &self.statics.compute
    }
}

impl<A: ClientCtx> HasGpuPreset for ApiClients<'_, A> {
    fn gpu_preset(&self) -> &domain::commands::compute::GpuPreset {
        &self.env.gpu
    }
}

impl<A: ClientCtx> HasPush for ApiClients<'_, A> {
    type Push = ApiGatewayPush;
    fn push(&self) -> &Self::Push {
        &self.statics.push
    }
}

impl<A: ClientCtx> HasAuthValidator for ApiClients<'_, A> {
    type Auth = EthAuth;
    fn authorizer(&self) -> &Self::Auth {
        &self.statics.authorizer
    }
}

impl<A: ClientCtx> HasWorkerTokenIssuer for ApiClients<'_, A> {
    type Issuer = WorkerJwt;
    fn worker_token_issuer(&self) -> &Self::Issuer {
        &self.statics.worker_tokens
    }
}

impl<A: ClientCtx> HasWorkerTokenValidator for ApiClients<'_, A> {
    type WorkerValidator = WorkerJwt;
    fn worker_token_validator(&self) -> &Self::WorkerValidator {
        &self.statics.worker_tokens
    }
}

impl<A: ClientCtx> HasDash for ApiClients<'_, A> {
    type Dash = DashHttp;
    fn dash(&self) -> &Self::Dash {
        &self.statics.dash
    }
}

impl<A: ClientCtx> HasRemoteShell for ApiClients<'_, A> {
    type Shell = RusshShell;
    fn remote_shell(&self) -> &Self::Shell {
        &self.statics.shell
    }
}

impl<A: ClientCtx> HasSshKeys for ApiClients<'_, A> {
    type Keys = S3SshKeys<S3Storage>;
    fn ssh_keys(&self) -> &Self::Keys {
        &self.statics.ssh_keys
    }
}

impl<A: ClientCtx> HasDashBootstrap for ApiClients<'_, A> {
    fn dash_bootstrap(&self) -> &DashBootstrap {
        &self.statics.dash_bootstrap
    }
}

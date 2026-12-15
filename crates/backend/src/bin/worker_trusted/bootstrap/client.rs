use std::{sync::Arc, time::Duration};

use aws_config::SdkConfig;
use domain::{ctx, storyboard::workflow::WorkflowKind};
use reqwest::header::{HeaderMap, HeaderValue};

use crate::env::{DiffusionEnv, RemoteEnv};
use backend::{
    application::{
        ports::clients::{
            container::{
                HasCivitai, HasDiffusion, HasModelStorage, HasNotification, HasUploadClient,
            },
            diffusions::DiffusionClient,
            inference_model_provider::InferenceModelProvider,
        },
        usecases::translations::traits::ClientCtx,
    },
    infras::{
        civitai::client::CivitaiAPI, diffusions::comfyui::ComfyUI, http::internal_builder,
        notifications::discord::Discord, plap::uploads::PlapUploads, storage::s3::S3Storage,
    },
};

/// Clients that don't depend on the request's `ctx::Context`, built once and shared.
struct StaticClients {
    model_storage: S3Storage,
}

impl StaticClients {
    fn new(env: &DiffusionEnv, config: &SdkConfig) -> Self {
        Self {
            model_storage: S3Storage::new(
                config.clone(),
                env.model_region
                    .as_str()
                    .try_into()
                    .expect("env.model_region must be a valid region"),
                env.model_bucket.clone(),
                env.model_rootdir.clone(),
                env.workdir.clone(),
                env.max_data_transfer,
                None,
            ),
        }
    }
}

pub struct EC2DiffusionClients<'a, C: ClientCtx> {
    ctx: &'a C,
    env: &'a DiffusionEnv,
    config: &'a SdkConfig,
    static_clients: Arc<StaticClients>,
}

impl<'a> EC2DiffusionClients<'a, ()> {
    pub fn new(env: &'a DiffusionEnv, config: &'a SdkConfig) -> Self {
        Self {
            ctx: &(),
            env,
            config,
            static_clients: Arc::new(StaticClients::new(env, config)),
        }
    }

    pub fn start(&self, context: &'a ctx::Context) -> EC2DiffusionClients<'a, ctx::Context> {
        EC2DiffusionClients::<'a, ctx::Context> {
            ctx: context,
            env: self.env,
            config: self.config,
            static_clients: self.static_clients.clone(),
        }
    }
}

impl<C: ClientCtx> HasModelStorage for EC2DiffusionClients<'_, C> {
    type ModelStorage = S3Storage;
    fn model_storage(&self) -> &Self::ModelStorage {
        &self.static_clients.model_storage
    }
}

impl HasDiffusion for EC2DiffusionClients<'_, ctx::Context> {
    fn diffusion(&self, kind: WorkflowKind) -> Box<dyn DiffusionClient> {
        let additional = HeaderMap::new();
        // every call only queues or looks up a prompt, none waits for the generation
        let builder = internal_builder(self.ctx, additional).timeout(Duration::from_secs(30));
        let client = builder.build().expect("client build must not fail");
        let comfyui = ComfyUI::new(client, self.env.host(kind).clone());
        Box::new(comfyui)
    }
}

/// only a remote worker with a webhook says anything
impl HasNotification for EC2DiffusionClients<'_, ctx::Context> {
    type Notification = Option<Discord>;
    fn notification(&self) -> Self::Notification {
        let discord = self.env.remote.as_ref()?.discord.as_ref()?;
        Some(Discord::new(
            reqwest::Client::new(),
            discord.username.clone(),
            discord.webhook_url.clone(),
        ))
    }
}

impl HasCivitai for EC2DiffusionClients<'_, ctx::Context> {
    fn civitai(&self) -> Box<dyn InferenceModelProvider> {
        let mut additional = HeaderMap::new();
        let bearer = format!("Bearer {}", self.env.civitai_apikey);
        if let Ok(value) = HeaderValue::from_str(&bearer) {
            additional.insert(reqwest::header::AUTHORIZATION, value);
        }
        let builder = internal_builder(self.ctx, additional);
        let client = builder.build().expect("client build must not fail");
        Box::new(CivitaiAPI::new(
            client,
            self.env.civitai_host(),
            self.env.workdir.clone(),
        ))
    }
}

/// What uploads finished outputs: the api, logged in with the worker's wallet. The api signs
/// where each file goes, so this needs no AWS client.
pub struct Uploader {
    uploads: PlapUploads,
}

impl Uploader {
    pub fn new(env: &RemoteEnv) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(300))
            .build()?;
        let uploads = PlapUploads::new(http, env.api_base.clone(), &env.wallet_privkey)?;
        tracing::info!("wallet address: {}", uploads.address().get().s);
        Ok(Self { uploads })
    }
}

impl HasUploadClient for Uploader {
    type Upload = PlapUploads;
    fn upload_client(&self) -> &Self::Upload {
        &self.uploads
    }
}

use std::{sync::Arc, time::Duration};

use backend::{
    application::ports::clients::{
        container::{
            HasDiffusion, HasDownloader, HasUploadClient, HasWorkClient, HasWorkflowSource,
        },
        diffusions::DiffusionClient,
    },
    infras::{
        diffusions::comfyui::ComfyUI,
        downloader::HttpDownloader,
        plap::{worker_uploads::PlapWorkerUploads, worker_work::PlapWorkerWork},
    },
};

use domain::storyboard::workflow::WorkflowKind;

use crate::env::ExternalEnv;

/// The api, and whatever the urls it signs or hands out point at.
pub struct ExternalClients {
    uploads: PlapWorkerUploads,
    work: PlapWorkerWork,
    downloader: HttpDownloader,
    comfyui: Arc<ComfyUI>,
}

impl ExternalClients {
    pub fn new(env: &ExternalEnv) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(300))
            .build()?;
        let uploads = PlapWorkerUploads::new(http.clone(), env.api_base.clone(), env.token.clone());
        let work = PlapWorkerWork::new(http, env.api_base.clone(), env.token.clone());
        // a model takes as long as it takes: no total timeout, only one for a silent server.
        // No credentials either: the urls are signed
        let downloads = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .build()?;
        let downloader = HttpDownloader::new(downloads);
        // every call only queues or looks up a prompt, none waits for the generation
        let comfy = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()?;
        let comfyui = Arc::new(ComfyUI::new(comfy, env.comfy_host.clone()));
        Ok(Self {
            comfyui,
            uploads,
            work,
            downloader,
        })
    }
}

impl HasUploadClient for ExternalClients {
    type Upload = PlapWorkerUploads;
    fn upload_client(&self) -> &Self::Upload {
        &self.uploads
    }
}

impl HasWorkClient for ExternalClients {
    type Work = PlapWorkerWork;
    fn work_client(&self) -> &Self::Work {
        &self.work
    }
}

impl HasDownloader for ExternalClients {
    type Downloader = HttpDownloader;
    fn downloader(&self) -> &Self::Downloader {
        &self.downloader
    }
}

/// one ComfyUI for every kind
impl HasDiffusion for ExternalClients {
    fn diffusion(&self, _kind: WorkflowKind) -> Box<dyn DiffusionClient> {
        Box::new(self.comfyui.clone())
    }
}

/// the api: this box can't read model storage
impl HasWorkflowSource for ExternalClients {
    type Source = PlapWorkerWork;
    fn workflow_source(&self) -> &Self::Source {
        &self.work
    }
}

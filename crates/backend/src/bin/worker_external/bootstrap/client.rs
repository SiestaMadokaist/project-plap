use std::time::Duration;

use backend::{
    application::ports::clients::container::HasUploadClient,
    infras::plap::worker_uploads::PlapWorkerUploads,
};

use crate::env::ExternalEnv;

/// the only client this worker has: the api
pub struct ExternalClients {
    uploads: PlapWorkerUploads,
}

impl ExternalClients {
    pub fn new(env: &ExternalEnv) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(300))
            .build()?;
        let uploads = PlapWorkerUploads::new(http, env.api_base.clone(), env.token.clone());
        Ok(Self { uploads })
    }
}

impl HasUploadClient for ExternalClients {
    type Upload = PlapWorkerUploads;
    fn upload_client(&self) -> &Self::Upload {
        &self.uploads
    }
}

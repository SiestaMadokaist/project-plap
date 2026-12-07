use std::time::Duration;

use backend::{
    application::ports::clients::container::HasUploadClient, infras::plap::uploads::PlapUploads,
};

use crate::env::ExternalEnv;

/// the only client this worker has: the api
pub struct ExternalClients {
    uploads: PlapUploads,
}

impl ExternalClients {
    pub fn new(env: &ExternalEnv) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(300))
            .build()?;
        let uploads = PlapUploads::new(http, env.api_base.clone(), &env.wallet_privkey)?;
        tracing::info!("wallet address: {}", uploads.address().get().s);
        Ok(Self { uploads })
    }
}

impl HasUploadClient for ExternalClients {
    type Upload = PlapUploads;
    fn upload_client(&self) -> &Self::Upload {
        &self.uploads
    }
}

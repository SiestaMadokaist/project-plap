// #[cfg(feature = "datatransfer")]
use std::path::Path;
use std::path::PathBuf;

use crate::application::ports::clients::{
    inference_model_provider::InferenceModelProvider, model_resolver::ModelResolver,
};
use domain::{commands::transfer::ResolvedModel, errors::DomainError, storage::StoragePrefix};
use pkg::{
    civitai::{self, dto::model_version::ModelVersionDTO, typing},
    id::InferenceModelId,
    types::strings::URL,
};

pub struct CivitaiAPI {
    host: URL,
    client: reqwest::Client,
    workdir: StoragePrefix,
}

impl CivitaiAPI {
    pub fn new(client: reqwest::Client, host: URL, workdir: StoragePrefix) -> Self {
        Self {
            host,
            client,
            workdir,
        }
    }

    async fn send(&self, b: reqwest::RequestBuilder) -> anyhow::Result<reqwest::Response> {
        // let authorization = format!("Bearer {}", self.api_key);
        // attach the api-key when building the client.
        let res = b.send().await?;
        // let res = b.header("Authorization", authorization).send().await?;
        Ok(res)
    }

    #[cfg(feature = "future")]
    async fn model_detail(&self, id: &civitai::typing::ModelId) -> anyhow::Result<ModelDetailDTO> {
        let url = self.host.e("/api/v1/model").e(&id.to_string());
        let req = self.client.get(url.to_string());
        let resp = self.send(req).await?;
        let data = resp
            .json::<civitai::dto::model_detail::ModelDetailDTO>()
            .await?;
        Ok(data)
    }
}

#[async_trait::async_trait(?Send)]
impl InferenceModelProvider for CivitaiAPI {
    async fn get_detail(&self, id: &InferenceModelId) -> anyhow::Result<ModelVersionDTO> {
        let url = self.host.e("/api/v1/model-versions/").e(&id.to_string());
        let req = self.client.get(url.to_string());
        let resp = self.send(req).await?;
        // print!("resp: {}", &resp.json::<String>().await?);
        let data = resp
            .json::<civitai::dto::model_version::ModelVersionDTO>()
            .await?;
        Ok(data)
        // Err(DomainError::NotImplemented.into())
    }

    fn abs_path(&self, id: &InferenceModelId, t: &typing::ModelCategory, name: &str) -> PathBuf {
        let dst = format!("{}models/{}/{}_{}", self.workdir, t, id, name);
        PathBuf::from(dst)
    }

    // #[cfg(feature = "datatransfer")]
    async fn download(&self, id: &InferenceModelId, dst: &Path) -> anyhow::Result<()> {
        let url = self.host.e("/api/download/models/").e(&id.to_string());
        let req = self.client.get(url.to_string());
        let mut resp = self.send(req).await?.error_for_status()?;
        if let Some(parent) = dst.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let mut file = tokio::fs::File::create(dst).await?;
        while let Some(chunk) = resp.chunk().await? {
            use tokio::io::AsyncWriteExt;
            file.write_all(&chunk).await?;
        }
        Ok(())
    }
}

impl ModelResolver for CivitaiAPI {
    async fn resolve(&self, _version: &InferenceModelId) -> Result<ResolvedModel, DomainError> {
        todo!("civitai: get_detail, the redirect url, sha256 and size from its files")
    }
}

// #[cfg(feature = "datatransfer")]
use std::path::Path;
use std::path::PathBuf;

use crate::infras::http_error::reqwest_error;

use crate::application::ports::clients::{
    inference_model_provider::InferenceModelProvider, model_resolver::ModelResolver,
};
use domain::{commands::transfer::ResolvedModel, errors::DomainError, storage::StoragePrefix};
use pkg::{
    civitai::{self, dto::model_version::ModelVersionDTO, typing},
    id::InferenceModelId,
    types::strings::URL,
};

/// `NotFound` for a 404, which asking again will not change
fn found(response: reqwest::Response) -> Result<reqwest::Response, DomainError> {
    match response.status() {
        reqwest::StatusCode::NOT_FOUND => Err(DomainError::NotFound),
        status if !status.is_success() => Err(DomainError::ApiError(format!("civitai: {status}"))),
        _ => Ok(response),
    }
}

/// the sha256 and size in bytes of the file the download link serves
fn primary_file(detail: &serde_json::Value) -> (Option<String>, Option<u64>) {
    let file = detail["files"]
        .as_array()
        .and_then(|files| files.iter().find(|f| f["primary"].as_bool() == Some(true)));
    let Some(file) = file else {
        return (None, None);
    };
    let sha256 = file["hashes"]["SHA256"].as_str().map(str::to_lowercase);
    let size = file["sizeKB"]
        .as_f64()
        .map(|kb| (kb * 1024.0).round() as u64);
    (sha256, size)
}

#[derive(Debug)]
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
    async fn resolve(&self, version: &InferenceModelId) -> Result<ResolvedModel, DomainError> {
        let url = self
            .host
            .e("/api/v1/model-versions/")
            .e(&version.to_string());
        let response = self
            .client
            .get(url.to_string())
            .send()
            .await
            .map_err(reqwest_error)?;
        let detail: serde_json::Value = found(response)?.json().await.map_err(reqwest_error)?;
        // the files are not in `ModelVersionDTO`
        let (sha256, size) = primary_file(&detail);
        let dto: ModelVersionDTO = serde_json::from_value(detail)?;

        let url = self
            .host
            .e("/api/download/models/")
            .e(&version.to_string())
            .to_string();
        // only for where it redirects to, which needs no key: one byte, not the file
        let response = self
            .client
            .get(&url)
            .header(reqwest::header::RANGE, "bytes=0-0")
            .send()
            .await
            .map_err(reqwest_error)?;
        let response = found(response)?;
        let page = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/html"));
        if page || response.url().as_str() == url {
            return Err(DomainError::ApiError(
                "civitai gave no download link for it".into(),
            ));
        }
        Ok(ResolvedModel {
            version: *version,
            name: dto.name(),
            folder: dto.category(),
            url: URL(response.url().to_string()),
            sha256,
            size,
        })
    }
}

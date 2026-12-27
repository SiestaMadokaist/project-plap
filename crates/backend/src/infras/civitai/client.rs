// #[cfg(feature = "datatransfer")]
use std::path::Path;
use std::path::PathBuf;

use crate::infras::http_error::reqwest_error;

use crate::application::ports::clients::{
    inference_model_provider::InferenceModelProvider, model_catalog::ModelCatalog,
    model_resolver::ModelResolver,
};
use domain::{
    commands::transfer::ResolvedModel,
    errors::DomainError,
    saved_model::{SavedModel, SavedModelId},
    storage::StoragePrefix,
};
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

struct ServedFile {
    name: String,
    sha256: Option<String>,
    /// bytes
    size: Option<u64>,
}

/// The file the download link serves: the one marked `primary`, else `files[0]`. `None` if it has
/// no name.
fn served_file(detail: &serde_json::Value) -> Option<ServedFile> {
    let files = detail["files"].as_array()?;
    let file = files
        .iter()
        .find(|f| f["primary"].as_bool() == Some(true))
        .or_else(|| files.first())?;
    Some(ServedFile {
        name: file["name"].as_str()?.to_string(),
        sha256: file["hashes"]["SHA256"].as_str().map(str::to_lowercase),
        size: file["sizeKB"]
            .as_f64()
            .map(|kb| (kb * 1024.0).round() as u64),
    })
}

/// The model's page on civitai's site at `host`, from civitai's answer about a version of it.
fn model_page(host: &URL, detail: &serde_json::Value) -> Option<String> {
    let model = detail["modelId"].as_u64()?;
    Some(host.e("/models/").e(&model.to_string()).0)
}

/// The entry to save for `version`, from civitai's answer about it. The name keeps civitai's own
/// spelling: it is only shown.
fn saved_model(
    version: &InferenceModelId,
    detail: serde_json::Value,
) -> Result<SavedModel, DomainError> {
    let missing = |what: &str| DomainError::ApiError(format!("civitai names no {what} for it"));
    let file = served_file(&detail).ok_or_else(|| missing("file"))?;
    let model = detail["model"]["name"]
        .as_str()
        .ok_or_else(|| missing("model"))?;
    let name = match detail["name"].as_str() {
        Some(version_name) => format!("{model} - {version_name}"),
        None => model.to_string(),
    };
    let base_model = detail["baseModel"].as_str().unwrap_or_default().to_string();
    let dto: ModelVersionDTO = serde_json::from_value(detail)?;
    Ok(SavedModel {
        id: SavedModelId::Civitai { version: *version },
        name,
        base_model,
        folder: dto.category(),
        filename: Some(file.name),
        family: None,
        page: None,
        size: file.size,
    })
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

    /// civitai's answer about one version, as it sent it: the files are not in `ModelVersionDTO`
    async fn version_detail(
        &self,
        version: &InferenceModelId,
    ) -> Result<serde_json::Value, DomainError> {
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
        found(response)?.json().await.map_err(reqwest_error)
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
        // the name alone, as every box has it: two versions of one file name replace each other
        let _ = id;
        let dst = format!("{}models/{}/{}", self.workdir, t, name);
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

impl ModelCatalog for CivitaiAPI {
    async fn describe(&self, version: &InferenceModelId) -> Result<SavedModel, DomainError> {
        let detail = self.version_detail(version).await?;
        let page = model_page(&self.host, &detail);
        Ok(SavedModel {
            page,
            ..saved_model(version, detail)?
        })
    }
}

impl ModelResolver for CivitaiAPI {
    async fn resolve(&self, version: &InferenceModelId) -> Result<ResolvedModel, DomainError> {
        let detail = self.version_detail(version).await?;
        let file = served_file(&detail)
            .ok_or_else(|| DomainError::ApiError("civitai names no file for it".into()))?;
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
            filename: file.name,
            folder: dto.category(),
            url: URL(response.url().to_string()),
            sha256: file.sha256,
            size: file.size,
        })
    }
}

#[cfg(test)]
mod saved_model_tests {
    use super::*;

    fn sample(name: &str) -> serde_json::Value {
        let path = format!(
            "{}/../../samples/inputs/jsons/infras/civitai/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn the_page_is_the_models_not_the_versions() {
        let host = URL("https://civitai.example".into());
        let detail = serde_json::json!({"id": 2, "modelId": 7});
        assert_eq!(
            model_page(&host, &detail).as_deref(),
            Some("https://civitai.example/models/7")
        );
        assert_eq!(model_page(&host, &serde_json::json!({})), None);
    }

    #[test]
    fn a_version_is_saved_under_both_names_with_what_civitai_says_of_it() {
        let detail = sample("resp.version.lora.json");
        let model = saved_model(&InferenceModelId(2116314), detail.clone()).unwrap();
        assert_eq!(model.id.sort_key(), "civitai#2116314");
        let expected = format!(
            "{} - {}",
            detail["model"]["name"].as_str().unwrap(),
            detail["name"].as_str().unwrap()
        );
        assert_eq!(model.name, expected);
        assert_eq!(model.base_model, detail["baseModel"].as_str().unwrap());
        assert!(matches!(model.folder, typing::ModelCategory::Loras));
        assert!(model.size.unwrap() > 0);
        assert!(model.filename.unwrap().ends_with(".safetensors"));
    }

    #[test]
    fn a_version_with_no_file_is_not_saved() {
        let mut detail = sample("resp.version.checkpoint.json");
        detail["files"] = serde_json::json!([]);
        assert!(matches!(
            saved_model(&InferenceModelId(1), detail),
            Err(DomainError::ApiError(_))
        ));
    }
}

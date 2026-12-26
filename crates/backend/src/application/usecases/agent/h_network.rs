// #[cfg(feature = "datatransfer")]
use crate::application::ports::clients::{
    container::{HasCivitai, HasModelStorage, HasNotification},
    notification::NotificationClient,
    storage::StorageClient,
};
// #[cfg(feature = "datatransfer")]
use domain::{
    commands::command::Progression,
    commands::network::{ModelDst, ModelSrc, NetworkArgs},
    commands::transfer::box_filename,
    errors::DomainError,
    storage::StoragePath,
};
use pkg::{
    civitai::dto::model_version::ModelVersionDTO,
    macros::trait_clients,
};
trait_clients!(
    HandleNetworkClients,
    HasModelStorage,
    HasCivitai,
    HasNotification
);

/// a download bigger than this is worth telling someone about: it takes long enough to walk away
const LARGE_DOWNLOAD_BYTES: u64 = 5 * 1024 * 1024 * 1024;

pub struct HandleNetwork<'a, C: HandleNetworkClients> {
    clients: &'a C,
    args: &'a NetworkArgs,
    // c: StorageClient
    // network command always complete in 1 execution?
    progress: Progression,
}

// #[cfg(feature = "datatransfer")]
impl<'a, C: HandleNetworkClients> HandleNetwork<'a, C> {
    pub fn new(clients: &'a C, args: &'a NetworkArgs, progress: Progression) -> Self {
        Self {
            clients,
            args,
            progress,
        }
    }

    /// `<folder>/<name>`, so that a copy to `models/` keeps the name
    fn remote_path(mv: &ModelVersionDTO, name: &str) -> StoragePath {
        StoragePath(format!("{}/{name}", mv.category()))
    }

    /// Says so if `what`, now on this machine, was big. A message that fails changes nothing:
    /// the download is done.
    async fn announce_if_large(&self, what: &str, bytes: u64) {
        if bytes <= LARGE_DOWNLOAD_BYTES {
            return;
        }
        let gib = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let message = format!("Downloaded {what} ({gib:.1} GiB).");
        if let Err(e) = self.clients.notification().notify(&message).await {
            tracing::warn!("could not say that {what} was downloaded: {e}");
        }
    }

    async fn handle_network(&self) -> Result<Progression, DomainError> {
        let arg = self.args;
        let mut progress = self.progress.clone();
        let result: Result<Progression, DomainError> = match &arg.src {
            ModelSrc::S3(s) => match &arg.dst {
                ModelDst::Local(d) => {
                    let storage = self.clients.model_storage();
                    let abs_path = storage.abs_path(&d.path);
                    let bytes = storage.download(&s.path, &abs_path).await?;
                    self.announce_if_large(&s.path.0, bytes).await;
                    if d.forward {
                        let fwd = d.path.to_str().unwrap_or_default();
                        if fwd.is_empty() {
                            let msg = "local path must be defined first";
                            let err = DomainError::Prerequisite(msg.into());
                            tracing::error!("error: {}", err.to_string());
                            Err(err)
                        } else {
                            let abs_path = storage.abs_path(&d.path);
                            tracing::info!(
                                "upload abs_path: {}",
                                abs_path.to_str().unwrap_or_default()
                            );
                            storage.upload(&abs_path, &StoragePath(fwd.into())).await?;
                            progress.increment();
                            Ok(progress)
                        }
                    } else {
                        progress.increment();
                        Ok(progress)
                    }
                }
                ModelDst::S3(_) => {
                    let msg = "transfer between s3 is not supported";
                    let err = DomainError::NotAllowed(msg.into());
                    Err(err)
                }
            },
            ModelSrc::Civitai(id) => match &arg.dst {
                ModelDst::S3(_) => {
                    let msg = "external to s3 must use local with forward = true";
                    let err = DomainError::NotAllowed(msg.into());
                    Err(err)
                }
                ModelDst::Local(args) => {
                    let api = self.clients.civitai();
                    let mv = api
                        .get_detail(id)
                        .await
                        .map_err(|x| DomainError::ApiError(x.to_string()))?;
                    // the name civitai gives it, the same on every box
                    let file = mv
                        .filename()
                        .map(box_filename)
                        .ok_or_else(|| DomainError::ApiError("civitai names no file for it".into()))?;
                    let path = api.abs_path(&mv.id, &mv.category(), &file);
                    api.download(id, &path)
                        .await
                        .map_err(|x| DomainError::HttpConnectionFailed(x.to_string()))?;
                    // a size that can't be read only means nothing is said
                    let bytes = tokio::fs::metadata(&path).await.map_or(0, |m| m.len());
                    self.announce_if_large(&mv.name(), bytes).await;
                    if args.forward {
                        let storage = self.clients.model_storage();
                        let model_path = Self::remote_path(&mv, &file);
                        // beside it, under the same stem, as the model list groups them
                        let stem = file.rsplit_once('.').map_or(file.as_str(), |(stem, _)| stem);
                        let info_path = Self::remote_path(&mv, &format!("{stem}.civitai.json"));
                        storage.upload(&path, &model_path).await?;
                        let info = serde_json::to_value(mv)?.to_string();
                        storage
                            .write(&info_path, &info.to_string().into_bytes())
                            .await?;
                    }
                    progress.increment();
                    Ok(progress)
                }
            },
        };
        result
    }

    pub async fn exec(&self) -> Progression {
        let result = self.handle_network().await;
        match result {
            Ok(p) => p,
            Err(e) => {
                let args = serde_json::to_string_pretty(self.args)
                    .unwrap_or("failed to deserialize args".into());
                tracing::error!(
                    "error: ({}) performing handle network\n```{}```",
                    e.to_string(),
                    args
                );
                let mut updated = self.progress.clone();
                updated.fail(&e);
                updated
            }
        }
    }
}

#[cfg(all(test, feature = "datatransfer"))]
mod tests {

    use std::{path::PathBuf, rc::Rc};

    use super::*;
    use crate::application::ports::clients::{
        inference_model_provider::{InferenceModelProvider, MockInferenceModelProvider},
        storage::MockStorageClient,
    };
    use pkg::types::unit::{Index0, INDEX_ZERO};

    struct MockContainer {
        storage: MockStorageClient,
        civitai: Rc<MockInferenceModelProvider>,
        said: Said,
    }

    fn civitai() -> MockInferenceModelProvider {
        let buffer = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../samples/inputs/jsons/infras/civitai/resp.version.checkpoint.json"
        ))
        .expect("cannot find resp.version.checkpoint.json");
        let mv: ModelVersionDTO =
            serde_json::from_slice(&buffer).expect("cannot deserialize fixture");

        let mut civitai = MockInferenceModelProvider::new();
        civitai
            .expect_get_detail()
            .returning(move |_| Ok(mv.clone()));
        // civitai.abs_path(id, category, name)
        civitai
            .expect_abs_path()
            .returning(|_, _, _| PathBuf::from("/root/path/imp/to/x"));
        // #[cfg(feature = "datatransfer")]
        civitai.expect_download().returning(|_, _| Ok(()));
        civitai
    }

    fn storage() -> MockStorageClient {
        let storage = MockStorageClient::new();
        storage
    }

    impl MockContainer {
        fn new(storage: MockStorageClient, civitai: MockInferenceModelProvider) -> Rc<Self> {
            let s = Self {
                storage,
                civitai: Rc::new(civitai),
                said: Said::default(),
            };
            Rc::new(s)
        }
    }

    impl HasModelStorage for MockContainer {
        type ModelStorage = MockStorageClient;
        fn model_storage(&self) -> &Self::ModelStorage {
            &self.storage
        }
    }

    /// keeps what it was told
    #[derive(Clone, Default)]
    struct Said(Rc<std::cell::RefCell<Vec<String>>>);

    impl NotificationClient for Said {
        async fn notify(&self, info: &str) -> Result<(), DomainError> {
            self.0.borrow_mut().push(info.into());
            Ok(())
        }
    }

    impl HasNotification for MockContainer {
        type Notification = Said;
        fn notification(&self) -> Said {
            self.said.clone()
        }
    }

    impl HasCivitai for MockContainer {
        fn civitai(&self) -> Box<dyn InferenceModelProvider> {
            Box::new(self.civitai.clone())
        }
    }

    fn args() -> NetworkArgs {
        let buffer = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../samples/inputs/jsons/domain/commands/network2.json"
        ))
        .expect("cannot find network2.json");
        serde_json::from_slice(&buffer)
            .expect("cannot deserialize buffer to InferenceConfig<String>")
    }

    #[tokio::test]
    async fn s32localhost() -> Result<(), DomainError> {
        let mut storage = tests::storage();
        let civitai = tests::civitai();
        storage.expect_upload().returning(|_, _| Ok(()));
        storage.expect_write().returning(|_, _| Ok(()));
        let clients = MockContainer::new(storage, civitai);
        let args = tests::args();
        let handler = HandleNetwork::new(
            clients.as_ref(),
            &args,
            Progression::new(Index0(1), INDEX_ZERO),
        );
        let result = handler.exec().await;
        assert!(result.is_done());
        Ok(())
    }

    /// copies `bytes` from s3 to this machine, and gives back what was said about it
    async fn said_after_downloading(bytes: u64) -> Vec<String> {
        let mut storage = MockStorageClient::new();
        storage.expect_abs_path().returning(|p| p.to_path_buf());
        storage.expect_download().returning(move |_, _| Ok(bytes));
        let clients = MockContainer::new(storage, tests::civitai());
        let args: NetworkArgs = serde_json::from_value(serde_json::json!({
            "src": {"provider": "s3", "data": {"bucket": "b", "path": "setup/minimax/"}},
            "dst": {"provider": "localhost", "data": {"forward": false, "path": "models/"}},
        }))
        .unwrap();
        let progress = Progression::new(Index0(1), INDEX_ZERO);
        let result = HandleNetwork::new(clients.as_ref(), &args, progress)
            .exec()
            .await;
        assert!(result.is_done());
        let said = clients.said.0.borrow().clone();
        said
    }

    #[tokio::test]
    async fn only_a_download_over_5_gib_is_announced() {
        assert!(said_after_downloading(LARGE_DOWNLOAD_BYTES)
            .await
            .is_empty());
        assert_eq!(
            said_after_downloading(48 * 1024 * 1024 * 1024).await,
            ["Downloaded setup/minimax/ (48.0 GiB)."]
        );
    }

    #[tokio::test]
    async fn can_handle_error() -> Result<(), DomainError> {
        let args = tests::args();
        let civitai = tests::civitai();
        let mut storage = MockStorageClient::new();
        storage.expect_upload().returning(|_, _| Ok(()));
        storage
            .expect_write()
            .returning(|_path, _data| Err(DomainError::Disconnected("service error".into())));
        let clients = MockContainer::new(storage, civitai);
        let handler = HandleNetwork::new(
            clients.as_ref(),
            &args,
            Progression::new(Index0(1), INDEX_ZERO),
        );
        let result = handler.exec().await;
        assert!(result.is_failed());
        Ok(())
    }
}

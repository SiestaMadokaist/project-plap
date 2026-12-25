use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use domain::{errors::DomainError, storage::StoragePath};

use crate::application::ports::clients::{
    prompts::{PromptName, PromptSource},
    storage::StorageClient,
};

/// how long a prompt is kept before the storage is read again
const TTL: Duration = Duration::from_secs(60 * 60);

/// Prompts read from a storage whose root folder holds them, each kept for an hour. A failed read, or an
/// empty file, is not kept.
#[derive(Debug)]
pub struct StoredPrompts<S> {
    storage: S,
    kept: Mutex<HashMap<PromptName, (Instant, String)>>,
}

impl<S: StorageClient> StoredPrompts<S> {
    pub fn new(storage: S) -> Self {
        Self {
            storage,
            kept: Mutex::default(),
        }
    }
}

impl<S: StorageClient> PromptSource for StoredPrompts<S> {
    async fn prompt(&self, name: PromptName) -> Result<String, DomainError> {
        // a poisoned lock still holds whole entries
        let kept = self
            .kept
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&name)
            .filter(|(at, _)| at.elapsed() < TTL)
            .map(|(_, prompt)| prompt.clone());
        if let Some(prompt) = kept {
            return Ok(prompt);
        }
        // not locked while reading: two first requests may both read, which is harmless
        let path = StoragePath(name.file().into());
        let prompt = self.storage.read(&path).await?;
        if prompt.trim().is_empty() {
            return Err(DomainError::Prerequisite(format!("{path} is empty")));
        }
        self.kept
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name, (Instant::now(), prompt.clone()));
        Ok(prompt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::ports::clients::storage::MockStorageClient;

    #[tokio::test]
    async fn each_prompt_is_read_once_from_its_own_file() {
        let mut storage = MockStorageClient::new();
        for file in ["refine-image.txt", "translate.txt"] {
            storage
                .expect_read()
                .withf(move |path| path.0 == file)
                .once()
                .returning(|path| Ok(path.0.clone()));
        }
        let prompts = StoredPrompts::new(storage);
        for _ in 0..2 {
            let image = prompts.prompt(PromptName::RefineImage).await.unwrap();
            assert_eq!(image, "refine-image.txt");
            let translate = prompts.prompt(PromptName::Translate).await.unwrap();
            assert_eq!(translate, "translate.txt");
        }
    }

    #[tokio::test]
    async fn an_empty_file_is_refused_and_not_kept() {
        let mut storage = MockStorageClient::new();
        storage
            .expect_read()
            .times(2)
            .returning(|_| Ok(" \n".into()));
        let prompts = StoredPrompts::new(storage);
        for _ in 0..2 {
            let result = prompts.prompt(PromptName::RefineVideo).await;
            assert!(matches!(result, Err(DomainError::Prerequisite(_))));
        }
    }
}

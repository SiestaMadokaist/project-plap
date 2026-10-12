use domain::{
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
    storyboard::storyline::{Storyline, StorylineId},
};
use pkg::auth::claims::Username;

use crate::{
    application::ports::{
        clients::storage::StorageClient, repository::story::StoryTemplateRepository,
    },
    infras::storage::s3::S3Storage,
};

pub struct S3StoryRepository {
    storage: S3Storage,
}

impl S3StoryRepository {
    pub fn new(storage: S3Storage) -> Self {
        Self { storage }
    }

    /// stories are scoped to their owner: the object key (below the storage's
    /// `rootdir`) is always `<username>/<story_id>`.
    fn key(owner: &Username, id: &StorylineId) -> StoragePath {
        StoragePath(format!("{}/{}", owner.0, id.0))
    }
}

impl StoryTemplateRepository for S3StoryRepository {
    async fn get(&self, owner: &Username, id: &StorylineId) -> Result<Storyline, DomainError> {
        let path = Self::key(owner, id);
        let data = self.storage.read(&path).await?;
        let json = serde_json::from_str::<Storyline>(&data)?;
        Ok(json)
    }

    async fn list(
        &self,
        owner: &Username,
        recursive: bool,
    ) -> Result<Vec<StorylineId>, DomainError> {
        // the trailing slash makes S3 list what is inside the folder, not the folder
        let prefix = StoragePrefix(format!("{}/", owner.0));
        let items = self.storage.ls(&prefix, recursive).await?;
        // `ls` yields prefix-relative keys (`<username>/<story_id>`);
        // the story id is just the last path segment.
        let ids = items
            .paths
            .into_iter()
            .filter_map(|p| p.0.rsplit('/').next().map(str::to_owned))
            .filter(|name| !name.is_empty())
            .map(StorylineId)
            .collect();
        Ok(ids)
    }

    async fn write(&self, owner: &Username, payload: &Storyline) -> Result<Storyline, DomainError> {
        let path = Self::key(owner, payload.id());
        let data = serde_json::to_vec(payload)?;
        self.storage.write(&path, &data).await?;
        Ok(payload.clone())
    }

    async fn delete(&self, owner: &Username, id: &StorylineId) -> Result<(), DomainError> {
        let path = Self::key(owner, id);
        self.storage.delete(&path).await
    }
}

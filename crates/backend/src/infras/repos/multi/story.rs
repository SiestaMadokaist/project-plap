use domain::{
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
    storyboard::{
        storyline::{Storyline, StorylineId},
        workflow::Theme,
    },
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
    /// `rootdir`) is always `<username>/<theme>/<name>.json`.
    fn key(owner: &Username, id: &StorylineId) -> StoragePath {
        StoragePath(format!("{}/{}", owner.0, id.file()))
    }
}

/// The themes among `folders`, which `ls` gives as `<username>/<theme>/`. Anything else (an old
/// flat story, a stray folder) is not a theme.
fn themes_in(owner: &Username, folders: &[StoragePrefix]) -> Vec<Theme> {
    let own = format!("{}/", owner.0);
    let mut themes: Vec<Theme> = folders
        .iter()
        .filter_map(|folder| {
            let theme = folder.0.strip_prefix(&own)?.strip_suffix('/')?;
            Theme::try_from(theme.to_string()).ok()
        })
        .collect();
    themes.sort();
    themes
}

/// The stories among `paths`, which `ls` gives as `<username>/<theme>/<name>.json`, sorted by
/// name. What isn't named like a story of that theme is not one.
fn stories_in(owner: &Username, theme: &Theme, paths: &[StoragePath]) -> Vec<StorylineId> {
    let own = format!("{}/", owner.0);
    let mut ids: Vec<StorylineId> = paths
        .iter()
        .filter_map(|path| StorylineId::from_file(path.0.strip_prefix(&own)?))
        .filter(|id| &id.theme == theme)
        .collect();
    ids.sort_by(|a, b| a.name.cmp(&b.name));
    ids
}

impl StoryTemplateRepository for S3StoryRepository {
    async fn get(&self, owner: &Username, id: &StorylineId) -> Result<Storyline, DomainError> {
        let path = Self::key(owner, id);
        let data = self.storage.read(&path).await?;
        let json = serde_json::from_str::<Storyline>(&data)?;
        Ok(json)
    }

    async fn themes(&self, owner: &Username) -> Result<Vec<Theme>, DomainError> {
        // the trailing slash makes S3 list what is inside the folder; its subfolders come
        // back as prefixes: `<username>/<theme>/`
        let prefix = StoragePrefix(format!("{}/", owner.0));
        let tree = self.storage.ls(&prefix, false).await?;
        Ok(themes_in(owner, &tree.prefixes))
    }

    async fn list(&self, owner: &Username, theme: &Theme) -> Result<Vec<StorylineId>, DomainError> {
        let prefix = StoragePrefix(format!("{}/{theme}/", owner.0));
        let tree = self.storage.ls(&prefix, false).await?;
        Ok(stories_in(owner, theme, &tree.paths))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn alice() -> Username {
        Username("alice".into())
    }

    fn theme(name: &str) -> Theme {
        Theme::try_from(name.to_string()).unwrap()
    }

    #[test]
    fn the_themes_are_the_folders_of_the_owner_sorted() {
        let folders: Vec<StoragePrefix> = [
            "alice/city-night/",
            "alice/beach-vacation/",
            // not themes: a bad name, and someone else's
            "alice/Bad Theme/",
            "bob/city-night/",
            "alice/",
        ]
        .iter()
        .map(|f| StoragePrefix(f.to_string()))
        .collect();
        assert_eq!(
            themes_in(&alice(), &folders),
            vec![theme("beach-vacation"), theme("city-night")]
        );
    }

    #[test]
    fn the_stories_are_the_json_files_of_that_theme_sorted_by_name() {
        let paths: Vec<StoragePath> = [
            "alice/beach/v2.t2i.json",
            "alice/beach/v1.t2i.json",
            "alice/beach/v1.i2v.json",
            // not stories: an old flat one, a deeper folder, another theme, the wrong kind of name
            "alice/old-story",
            "alice/beach/sub/v3.t2i.json",
            "alice/city/v1.t2i.json",
            "alice/beach/notes.json",
            "alice/beach/v1.t2i",
        ]
        .iter()
        .map(|p| StoragePath(p.to_string()))
        .collect();
        let found: Vec<String> = stories_in(&alice(), &theme("beach"), &paths)
            .iter()
            .map(|id| id.to_string())
            .collect();
        assert_eq!(found, vec!["beach/v1.i2v", "beach/v1.t2i", "beach/v2.t2i"]);
    }
}

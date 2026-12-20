use domain::{
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
    storyboard::{
        preset::{Preset, PresetId},
        workflow::PRESETS_FOLDER,
    },
};
use pkg::auth::claims::Username;

use crate::{
    application::ports::{clients::storage::StorageClient, repository::preset::PresetRepository},
    infras::storage::s3::S3Storage,
};

/// Presets in the same storage (bucket and root folder) as the stories: the key, below the
/// storage's `rootdir`, is `<username>/presets/<category>/<name>.json`. No new bucket, no new IAM.
pub struct S3PresetRepository {
    storage: S3Storage,
}

impl S3PresetRepository {
    pub fn new(storage: S3Storage) -> Self {
        Self { storage }
    }

    /// `<username>/presets/<category>/<name>.json`
    fn key(_owner: &Username, _id: &PresetId) -> StoragePath {
        todo!("presets: <owner>/presets/<category>/<name>.json (PRESETS_FOLDER, PresetId::file)")
    }

    /// `<username>/presets/`, what `ls` takes to list the folder
    #[allow(dead_code)] // skeleton: `list` and `presets_in` will use it
    fn folder(owner: &Username) -> StoragePrefix {
        StoragePrefix(format!("{}/{PRESETS_FOLDER}/", owner.0))
    }
}

/// The presets among `paths`, which a recursive `ls` of the owner's folder gives as
/// `<username>/presets/<category>/<name>.json`, sorted by category, then name. What isn't named
/// like a preset of that owner (a file straight in `presets/`, a deeper folder, not `.json`, an
/// invalid category or name) is not one: one level of category, no more.
#[allow(dead_code)] // skeleton: `list` will call it
fn presets_in(_owner: &Username, _paths: &[StoragePath]) -> Vec<PresetId> {
    todo!("presets: keep what PresetId::from_file reads below the folder, sorted")
}

impl PresetRepository for S3PresetRepository {
    async fn list(&self, _owner: &Username) -> Result<Vec<PresetId>, DomainError> {
        todo!("presets: storage.ls(<owner>/presets/, recursive: true) (the categories are folders), presets_in")
    }

    async fn get(&self, owner: &Username, id: &PresetId) -> Result<Preset, DomainError> {
        let path = Self::key(owner, id);
        // `S3Storage::read` says every failure is a lost connection, a missing object too, so
        // whether it is there is asked first (listing by its exact key)
        let found = self
            .storage
            .ls(&StoragePrefix(path.0.clone()), false)
            .await?;
        if !found.paths.contains(&path) {
            return Err(DomainError::NotFound);
        }
        let mut preset: Preset = serde_json::from_str(&self.storage.read(&path).await?)?;
        // the file's path is the preset's id: one edited by hand to say another would be listed
        // under one id and read under the other
        preset.id = id.clone();
        Ok(preset)
    }

    async fn write(&self, owner: &Username, preset: &Preset) -> Result<Preset, DomainError> {
        let path = Self::key(owner, &preset.id);
        self.storage
            .write(&path, &serde_json::to_vec(preset)?)
            .await?;
        Ok(preset.clone())
    }

    async fn delete(&self, owner: &Username, id: &PresetId) -> Result<(), DomainError> {
        self.storage.delete(&Self::key(owner, id)).await
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::preset::{PresetCategory, PresetName};

    use super::*;

    fn alice() -> Username {
        Username("alice".into())
    }

    fn id(category: &str, name: &str) -> PresetId {
        PresetId {
            category: PresetCategory(category.into()),
            name: PresetName(name.into()),
        }
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    fn a_preset_is_kept_under_its_owners_presets_folder_and_its_category() {
        let key = S3PresetRepository::key(&alice(), &id("characters", "zongli"));
        assert_eq!(key.0, "alice/presets/characters/zongli.json");
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    fn the_presets_are_the_json_files_one_level_down_sorted_by_category_then_name() {
        let paths: Vec<StoragePath> = [
            "alice/presets/characters/zongli.json",
            "alice/presets/background/cybercity.json",
            "alice/presets/characters/ayaka.json",
            // not presets: no category, too deep, not json, a bad name, someone else's, a story
            "alice/presets/old.json",
            "alice/presets/characters/sub/x.json",
            "alice/presets/characters/notes.txt",
            "alice/presets/characters/Bad Name.json",
            "alice/presets/Bad Category/x.json",
            "bob/presets/characters/bob.json",
            "alice/beach/v1.t2i.json",
        ]
        .iter()
        .map(|p| StoragePath(p.to_string()))
        .collect();
        let found: Vec<String> = presets_in(&alice(), &paths)
            .iter()
            .map(PresetId::to_string)
            .collect();
        assert_eq!(
            found,
            [
                "background/cybercity",
                "characters/ayaka",
                "characters/zongli"
            ]
        );
    }
}

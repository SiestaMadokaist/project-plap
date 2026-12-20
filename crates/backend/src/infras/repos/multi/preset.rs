use domain::{
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
    storyboard::{
        preset::{Preset, PresetName},
        workflow::PRESETS_FOLDER,
    },
};
use pkg::auth::claims::Username;

use crate::{
    application::ports::{clients::storage::StorageClient, repository::preset::PresetRepository},
    infras::storage::s3::S3Storage,
};

/// Presets in the same storage (bucket and root folder) as the stories: the key, below the
/// storage's `rootdir`, is `<username>/presets/<name>.json`. No new bucket, no new IAM.
pub struct S3PresetRepository {
    storage: S3Storage,
}

impl S3PresetRepository {
    pub fn new(storage: S3Storage) -> Self {
        Self { storage }
    }

    /// `<username>/presets/<name>.json`
    fn key(owner: &Username, name: &PresetName) -> StoragePath {
        StoragePath(format!("{}/{PRESETS_FOLDER}/{}", owner.0, name.file()))
    }

    /// `<username>/presets/`, what `ls` takes to list the folder
    fn folder(owner: &Username) -> StoragePrefix {
        StoragePrefix(format!("{}/{PRESETS_FOLDER}/", owner.0))
    }
}

/// The presets among `paths`, which `ls` gives as `<username>/presets/<name>.json`, sorted by
/// name. What isn't named like a preset of that owner (a deeper folder, a file that isn't
/// `.json`, an invalid name) is not one.
fn presets_in(owner: &Username, paths: &[StoragePath]) -> Vec<PresetName> {
    let folder = S3PresetRepository::folder(owner);
    let mut names: Vec<PresetName> = paths
        .iter()
        .filter_map(|path| PresetName::from_file(path.0.strip_prefix(&folder.0)?))
        .collect();
    names.sort();
    names
}

impl PresetRepository for S3PresetRepository {
    async fn list(&self, owner: &Username) -> Result<Vec<PresetName>, DomainError> {
        // the trailing slash makes S3 list what is inside the folder
        let tree = self.storage.ls(&Self::folder(owner), false).await?;
        Ok(presets_in(owner, &tree.paths))
    }

    async fn get(&self, owner: &Username, name: &PresetName) -> Result<Preset, DomainError> {
        let path = Self::key(owner, name);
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
        // the file's name is the preset's name: one edited by hand to say another would be listed
        // under one name and read under the other
        preset.name = name.clone();
        Ok(preset)
    }

    async fn write(&self, owner: &Username, preset: &Preset) -> Result<Preset, DomainError> {
        let path = Self::key(owner, &preset.name);
        self.storage
            .write(&path, &serde_json::to_vec(preset)?)
            .await?;
        Ok(preset.clone())
    }

    async fn delete(&self, owner: &Username, name: &PresetName) -> Result<(), DomainError> {
        self.storage.delete(&Self::key(owner, name)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice() -> Username {
        Username("alice".into())
    }

    #[test]
    fn a_preset_is_kept_under_its_owners_presets_folder() {
        let key = S3PresetRepository::key(&alice(), &PresetName("zongli".into()));
        assert_eq!(key.0, "alice/presets/zongli.json");
    }

    #[test]
    fn the_presets_are_the_json_files_of_the_folder_sorted_by_name() {
        let paths: Vec<StoragePath> = [
            "alice/presets/zongli.json",
            "alice/presets/ayaka.json",
            // not presets: a deeper folder, not json, a bad name, someone else's, a story
            "alice/presets/sub/x.json",
            "alice/presets/notes.txt",
            "alice/presets/Bad Name.json",
            "bob/presets/bob.json",
            "alice/beach/v1.t2i.json",
        ]
        .iter()
        .map(|p| StoragePath(p.to_string()))
        .collect();
        let found: Vec<String> = presets_in(&alice(), &paths)
            .into_iter()
            .map(|n| n.0)
            .collect();
        assert_eq!(found, ["ayaka", "zongli"]);
    }
}

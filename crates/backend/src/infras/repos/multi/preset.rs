use domain::{
    errors::DomainError,
    storage::StoragePath,
    storyboard::preset::{Preset, PresetName},
};
use pkg::auth::claims::Username;

use crate::{
    application::ports::repository::preset::PresetRepository, infras::storage::s3::S3Storage,
};

/// Presets in the same storage (bucket and root folder) as the stories: the key, below the
/// storage's `rootdir`, is `<username>/presets/<name>.json`. No new bucket, no new IAM.
pub struct S3PresetRepository {
    #[allow(dead_code)] // skeleton: nothing reads it until the impl is written
    storage: S3Storage,
}

impl S3PresetRepository {
    pub fn new(_storage: S3Storage) -> Self {
        todo!("presets: keep the storage")
    }

    /// `<username>/presets/<name>.json`
    #[allow(dead_code)] // skeleton: the impl below doesn't call it yet
    fn key(_owner: &Username, _name: &PresetName) -> StoragePath {
        todo!("presets: <owner>/presets/<name>.json")
    }
}

/// The presets among `paths`, which `ls` gives as `<username>/presets/<name>.json`, sorted by
/// name. What isn't named like a preset of that owner (a deeper folder, a file that isn't
/// `.json`, an invalid name) is not one.
#[allow(dead_code)] // skeleton: the impl below doesn't call it yet
fn presets_in(_owner: &Username, _paths: &[StoragePath]) -> Vec<PresetName> {
    todo!("presets: keep what PresetName::from_file reads, sorted")
}

impl PresetRepository for S3PresetRepository {
    async fn list(&self, _owner: &Username) -> Result<Vec<PresetName>, DomainError> {
        todo!("presets: storage.ls(<owner>/presets/), presets_in")
    }

    async fn get(&self, _owner: &Username, _name: &PresetName) -> Result<Preset, DomainError> {
        todo!("presets: storage.read, parse; a missing object is NotFound")
    }

    async fn write(&self, _owner: &Username, _preset: &Preset) -> Result<Preset, DomainError> {
        todo!("presets: storage.write the json")
    }

    async fn delete(&self, _owner: &Username, _name: &PresetName) -> Result<(), DomainError> {
        todo!("presets: storage.delete")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice() -> Username {
        Username("alice".into())
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    fn a_preset_is_kept_under_its_owners_presets_folder() {
        let key = S3PresetRepository::key(&alice(), &PresetName("zongli".into()));
        assert_eq!(key.0, "alice/presets/zongli.json");
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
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

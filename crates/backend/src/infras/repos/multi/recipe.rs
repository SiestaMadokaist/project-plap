use domain::{
    errors::DomainError,
    recipe::{Recipe, RecipeName},
    storage::{StoragePath, StoragePrefix},
};
use pkg::auth::claims::Username;

use crate::{
    application::ports::{clients::storage::StorageClient, repository::recipe::RecipeRepository},
    infras::storage::s3::S3Storage,
};

/// Recipes in a storage of their own (`RECIPE_BUCKET`, `RECIPE_ROOTDIR`): below that root the key is
/// `<username>/<name>.json`.
///
/// The bucket is the model bucket for now, so the root **must not be under `MODEL_ROOTDIR`**: the
/// model endpoints read and delete what is there.
pub struct S3RecipeRepository {
    storage: S3Storage,
}

impl S3RecipeRepository {
    pub fn new(storage: S3Storage) -> Self {
        Self { storage }
    }

    /// `<username>/`
    fn folder(owner: &Username) -> StoragePrefix {
        StoragePrefix(format!("{}/", owner.0))
    }

    /// `<username>/<name>.json`
    fn key(owner: &Username, name: &RecipeName) -> StoragePath {
        StoragePath(format!("{}{name}.json", Self::folder(owner).0))
    }
}

/// The recipes among `paths` of the owner's folder, sorted. What isn't named like one (a deeper
/// file, not `.json`, an invalid name) is not one.
fn recipes_in(owner: &Username, paths: &[StoragePath]) -> Vec<RecipeName> {
    let folder = S3RecipeRepository::folder(owner);
    let mut names: Vec<RecipeName> = paths
        .iter()
        .filter_map(|path| path.0.strip_prefix(&folder.0)?.strip_suffix(".json"))
        .filter_map(|name| RecipeName::try_from(name.to_string()).ok())
        .collect();
    names.sort();
    names
}

impl RecipeRepository for S3RecipeRepository {
    async fn list(&self, owner: &Username) -> Result<Vec<RecipeName>, DomainError> {
        // TODO(limit): one `list_objects` call, so at most 1000 recipes, as the presets
        let found = self.storage.ls(&Self::folder(owner), false).await?;
        Ok(recipes_in(owner, &found.paths))
    }

    async fn get(&self, owner: &Username, name: &RecipeName) -> Result<Recipe, DomainError> {
        let text = self.storage.read(&Self::key(owner, name)).await?;
        let mut recipe: Recipe = serde_json::from_str(&text)?;
        // the path is the name: a file edited by hand to say another would be listed as one
        recipe.name = name.clone();
        Ok(recipe)
    }

    async fn write(&self, owner: &Username, recipe: &Recipe) -> Result<(), DomainError> {
        let path = Self::key(owner, &recipe.name);
        self.storage
            .write(&path, &serde_json::to_vec(recipe)?)
            .await
    }

    async fn delete(&self, owner: &Username, name: &RecipeName) -> Result<(), DomainError> {
        self.storage.delete(&Self::key(owner, name)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recipe_is_kept_under_its_owner() {
        let alice = Username("alice".into());
        let key = S3RecipeRepository::key(&alice, &RecipeName("caption".into()));
        assert_eq!(key.0, "alice/caption.json");
    }

    #[test]
    fn only_files_named_like_a_recipe_are_listed() {
        let alice = Username("alice".into());
        let paths: Vec<StoragePath> = [
            "alice/b.json",
            "alice/a.json",
            "alice/notes.txt",
            "alice/deeper/c.json",
            "alice/Bad.json",
            "bob/d.json",
        ]
        .iter()
        .map(|p| StoragePath(p.to_string()))
        .collect();
        let names: Vec<String> = recipes_in(&alice, &paths)
            .into_iter()
            .map(|n| n.0)
            .collect();
        assert_eq!(names, ["a", "b"]);
    }
}

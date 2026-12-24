use domain::{
    errors::DomainError,
    recipe::{Recipe, RecipeName},
};
use pkg::auth::claims::Username;

use crate::{
    application::ports::repository::recipe::RecipeRepository, infras::storage::s3::S3Storage,
};

/// Recipes in a storage of their own (`RECIPE_BUCKET`, `RECIPE_ROOTDIR`): below that root the key is
/// `<username>/recipes/<name>.json`.
///
/// The bucket is the model bucket for now, so the root **must not be under `MODEL_ROOTDIR`**: the
/// model endpoints read and delete what is there.
pub struct S3RecipeRepository {
    // skeleton: nothing reads it until the methods are written
    #[allow(dead_code)]
    storage: S3Storage,
}

impl S3RecipeRepository {
    pub fn new(storage: S3Storage) -> Self {
        Self { storage }
    }
}

impl RecipeRepository for S3RecipeRepository {
    async fn list(&self, _owner: &Username) -> Result<Vec<RecipeName>, DomainError> {
        todo!("recipe: `ls` of `<owner>/recipes/`, not recursive; skip what isn't `<name>.json`")
    }

    async fn get(&self, _owner: &Username, _name: &RecipeName) -> Result<Recipe, DomainError> {
        todo!("recipe: as `S3PresetRepository::get`; the path's name wins over the file's")
    }

    async fn write(&self, _owner: &Username, _recipe: &Recipe) -> Result<(), DomainError> {
        todo!("recipe: write the json at `<owner>/recipes/<name>.json`")
    }

    async fn delete(&self, _owner: &Username, _name: &RecipeName) -> Result<(), DomainError> {
        todo!("recipe: delete the object; one that isn't there is Ok")
    }
}

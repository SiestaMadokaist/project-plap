use domain::{
    errors::DomainError,
    recipe::{Recipe, RecipeName},
};
use pkg::auth::claims::Username;

/// A user's recipes. Scoped to the owner by the adapter: no name can reach another owner's.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait RecipeRepository {
    /// the names of `owner`'s recipes, sorted
    async fn list(&self, owner: &Username) -> Result<Vec<RecipeName>, DomainError>;

    /// `DomainError::NotFound` if there is no such recipe
    async fn get(&self, owner: &Username, name: &RecipeName) -> Result<Recipe, DomainError>;

    /// Creates it or replaces the one of that name; the last write wins.
    async fn write(&self, owner: &Username, recipe: &Recipe) -> Result<(), DomainError>;

    /// Idempotent: a recipe that isn't there is `Ok`.
    async fn delete(&self, owner: &Username, name: &RecipeName) -> Result<(), DomainError>;
}

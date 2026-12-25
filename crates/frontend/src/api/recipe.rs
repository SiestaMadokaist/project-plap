//! The caller's Ollama recipes (`/hq/ollama/recipes*`). The owner is always the caller: the
//! server takes it from the token.

use domain::{
    errors::DomainError,
    recipe::{Recipe, RecipeName},
};
use dto::{
    resources::recipes::{
        DeleteRecipePayload, ListRecipesResponse, ReadRecipePayload, ReadRecipeResponse,
        WriteRecipePayload,
    },
    response::{Placeholder, Response, DTO},
};
use gloo_net::http::Request;
use pkg::{auth::claims::JWT, types::strings::URL};

#[derive(Clone)]
pub struct RecipeApi {
    auth: JWT,
    host: URL,
}

impl RecipeApi {
    pub fn new(auth: JWT, host: URL) -> Self {
        Self { auth, host }
    }

    /// The names of the caller's recipes, sorted.
    pub async fn list(&self) -> Result<Vec<RecipeName>, DomainError> {
        let url = self.host.e("/hq/ollama/recipes");
        let request = Request::post(&url.0)
            .build()
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self.send::<ListRecipesResponse>(request).await?.recipes)
    }

    /// One recipe. `NotFound` if it was deleted since the list.
    pub async fn read(&self, name: RecipeName) -> Result<Recipe, DomainError> {
        let url = self.host.e("/hq/ollama/recipes/read");
        let request = Request::post(&url.0)
            .json(&ReadRecipePayload(name))
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        Ok(self.send::<ReadRecipeResponse>(request).await?.0)
    }

    /// Creates the recipe, or replaces the one of the same name.
    pub async fn write(&self, recipe: Recipe) -> Result<(), DomainError> {
        let url = self.host.e("/hq/ollama/recipes/create");
        let request = Request::post(&url.0)
            .json(&WriteRecipePayload(recipe))
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<Placeholder>(request).await?;
        Ok(())
    }

    pub async fn delete(&self, name: RecipeName) -> Result<(), DomainError> {
        let url = self.host.e("/hq/ollama/recipes/delete");
        let request = Request::post(&url.0)
            .json(&DeleteRecipePayload(name))
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        self.send::<Placeholder>(request).await?;
        Ok(())
    }

    async fn send<D: DTO>(&self, request: Request) -> Result<D, DomainError> {
        request.headers().set("Authorization", &self.auth.0);
        let reply: Response<D> = request
            .send()
            .await
            .map_err(|x| DomainError::HttpConnectionFailed(x.to_string()))?
            .json()
            .await
            .map_err(|x| DomainError::Serialize(x.to_string()))?;
        reply.get()
    }
}

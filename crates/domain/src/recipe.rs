//! An Ollama recipe: a saved set of what the Ollama page sends, to run it again. Kept by its owner
//! as `<username>/recipes/<name>.json`, flat: no category. Not a `storyboard::preset`.
//!
//! The Ollama server is not part of it: the browser keeps the host (`localStorage`). Neither are
//! images.

use pkg::types::error::FormatError;
use serde::{Deserialize, Serialize};

use crate::errors::DomainError;

/// The most characters either prompt holds. A choice, to keep a file small: nothing needs it.
pub const MAX_RECIPE_PROMPT_CHARS: usize = 20_000;

/// The file's name without `.json`: lowercase letters, digits, `_` and `-`
/// (`storyboard::workflow::is_plain`). It ends up in a storage key, so nothing that could leave
/// the folder is accepted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RecipeName(pub String);

impl TryFrom<String> for RecipeName {
    type Error = FormatError;
    fn try_from(_value: String) -> Result<Self, Self::Error> {
        todo!("recipe: the name, if `is_plain`, else `InvalidContent`")
    }
}

impl From<RecipeName> for String {
    fn from(value: RecipeName) -> String {
        value.0
    }
}

impl std::fmt::Display for RecipeName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    pub name: RecipeName,
    /// as Ollama names it (`hf.co/<user>/<repo>:<quant>`). Not checked against any server: the
    /// one it is run on may not have it
    pub model_name: String,
    /// empty: none is sent
    pub system_prompt: String,
    pub user_prompt: String,
    /// refused by Ollama for a model that can't reason
    pub think: bool,
    pub stream: bool,
}

impl Recipe {
    /// What the wire type can carry that is not allowed: a blank `model_name`, a prompt over
    /// `MAX_RECIPE_PROMPT_CHARS`. `ValidationError`.
    pub fn validate(&self) -> Result<(), DomainError> {
        todo!("recipe: the rules on `Recipe::validate`")
    }
}

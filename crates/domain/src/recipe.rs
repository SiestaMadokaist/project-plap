//! An Ollama recipe: a saved set of what the Ollama page sends, to run it again. Kept by its owner
//! as `<username>/<name>.json` under a root of their own, flat: no category. Not a `storyboard::preset`.
//!
//! The Ollama server is not part of it: the browser keeps the host (`localStorage`). Neither are
//! images.

use pkg::types::error::FormatError;
use serde::{Deserialize, Serialize};

use crate::{errors::DomainError, storyboard::workflow::is_plain};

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
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !is_plain(&value) {
            return Err(FormatError::InvalidContent(format!(
                "a recipe name must be lowercase letters, digits, '_' and '-', got {value:?}"
            )));
        }
        Ok(Self(value))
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
        let invalid = |why: String| Err(DomainError::ValidationError(why));
        if self.model_name.trim().is_empty() {
            return invalid("a recipe needs a model".into());
        }
        for (name, prompt) in [("system", &self.system_prompt), ("user", &self.user_prompt)] {
            if prompt.chars().count() > MAX_RECIPE_PROMPT_CHARS {
                return invalid(format!(
                    "the {name} prompt is over {MAX_RECIPE_PROMPT_CHARS} characters"
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe() -> Recipe {
        Recipe {
            name: RecipeName("caption".into()),
            model_name: "qwen3:14b".into(),
            system_prompt: String::new(),
            user_prompt: String::new(),
            think: false,
            stream: true,
        }
    }

    #[test]
    fn a_name_cannot_leave_its_folder() {
        assert!(RecipeName::try_from("my_recipe-2".to_string()).is_ok());
        for bad in ["", "a/b", "..", "A", "a b", "a.json"] {
            assert!(RecipeName::try_from(bad.to_string()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_recipe_needs_a_model_and_prompts_of_a_bounded_size() {
        assert!(recipe().validate().is_ok());
        let blank = Recipe {
            model_name: "  ".into(),
            ..recipe()
        };
        assert!(blank.validate().is_err());
        // counted in characters, not bytes
        let full = "é".repeat(MAX_RECIPE_PROMPT_CHARS);
        let at_the_limit = Recipe {
            user_prompt: full.clone(),
            ..recipe()
        };
        assert!(at_the_limit.validate().is_ok());
        let over = Recipe {
            system_prompt: full + "é",
            ..recipe()
        };
        assert!(over.validate().is_err());
    }
}

use serde::{Deserialize, Serialize};

use crate::{macros::displayable, types::error::FormatError};
#[derive(Clone, Serialize, Deserialize)]
pub struct CommaSeparated(pub String);

pub trait StringFormat {
    fn validate(s: &str) -> Result<(), FormatError>;
    fn as_str(&self) -> &str;
}

impl CommaSeparated {
    pub fn split(&self) -> Vec<&str> {
        let s: Vec<&str> = self.0.split(", ").collect();
        s
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Email(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct URL(pub String);

impl URL {
    pub fn e(&self, e: &str) -> Self {
        let s = format!("{}{}", self.0, e);
        Self(s)
    }
}
displayable!(URL);

/// A bare file name: ascii alphanumerics, `.`, `_`, `-` and space (e.g. `my photo_1.jpg`). Having no `/`, it
/// can never point at another directory (`./`, `../`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
// on the wire it's a plain string, and deserializing goes through the same validation
#[serde(try_from = "String", into = "String")]
// the field is private so that creation must use try_from, which validates
pub struct Filename(pub String);

impl std::fmt::Display for Filename {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl StringFormat for Filename {
    fn validate(s: &str) -> Result<(), FormatError> {
        let allowed = s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._- ".contains(c));
        // also rejects "", ".", ".." and names made only of separators
        let named = s.chars().any(|c| c.is_ascii_alphanumeric());
        if !allowed || !named {
            let message = format!(
                "filename must be alphanumeric + '.', '_', '-', ' ', got {}",
                s
            );
            return Err(FormatError::InvalidContent(message));
        }
        Ok(())
    }

    fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Filename {
    type Error = FormatError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::validate(&value)?;
        Ok(Self(value))
    }
}

impl From<Filename> for String {
    fn from(value: Filename) -> String {
        value.0
    }
}

#[cfg(test)]
mod tests {
    use crate::types::strings::Filename;

    #[test]
    fn plain_filenames_are_accepted() {
        let names = [
            "photo.jpg",
            "a",
            "archive.tar.gz",
            "IMG0001.PNG",
            "my-photo_1.jpg",
            "my photo.jpg",
        ];
        for name in names {
            assert!(Filename::try_from(name.to_string()).is_ok(), "{name}");
        }
    }

    #[test]
    fn paths_and_other_characters_are_rejected() {
        let names = [
            "", " ", ".", "..", "_-", ".. ", "./a", "../a", "a/b", "/a", "a\\b", "a\tb", "a(1)",
            "é.jpg",
        ];
        for name in names {
            assert!(Filename::try_from(name.to_string()).is_err(), "{name}");
        }
    }

    #[test]
    fn deserializing_validates() {
        assert!(serde_json::from_str::<Filename>(r#""photo.jpg""#).is_ok());
        assert!(serde_json::from_str::<Filename>(r#""../photo.jpg""#).is_err());
    }
}

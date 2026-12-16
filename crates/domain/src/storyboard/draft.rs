use chrono::Utc;
use pkg::{
    auth::{attribution::draft_of_file_name, claims::Username},
    prompt::{base::Params, evaluated::Evaluated, raw::Raw},
    types::strings::URL,
};
use serde::{Deserialize, Serialize};

/// Names a draft, so that its output can find the way back to it. It ends up in a file name, so
/// only what [`DraftID::new`] could have made is read.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
#[serde(try_from = "String")]
pub struct DraftID(String);

/// longest id that is read
const MAX_DRAFT_ID: usize = 128;

impl TryFrom<String> for DraftID {
    type Error = String;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-".contains(c);
        if s.is_empty() || s.len() > MAX_DRAFT_ID || !s.chars().all(allowed) {
            return Err("not a draft id".into());
        }
        Ok(Self(s))
    }
}

impl DraftID {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// the draft an output file is for, if its name says one
    pub fn from_file_name(name: &str) -> Option<Self> {
        Self::try_from(draft_of_file_name(name)?.to_string()).ok()
    }

    pub fn new(name: Username, created_at: chrono::DateTime<Utc>) -> Self {
        let s1 = name.0.as_str();
        let s2 = created_at.timestamp_micros().to_string();
        Self([s1, s2.as_str()].join("-"))
    }
}

use crate::storyboard::inference::InferenceArgs;
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Draft {
    // Option to accommodate existing Templates.
    #[serde(default)]
    pub id: Option<DraftID>,
    pub raw: Raw,
    pub evaluated: Option<Evaluated>,
    pub args: InferenceArgs,
    pub preview: Option<URL>,
}

impl Draft {
    pub fn set_params(&mut self, params: &Params) {
        self.raw.set_params(params);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_that_could_leave_its_file_name_is_not_read() {
        let read = |s: &str| serde_json::from_value::<DraftID>(s.into());
        assert!(read("alice-1700000000000000").is_ok());
        for bad in ["", "../x", "a/b", "a.b", "A", &"a".repeat(129)] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}

//! Naming things: a workflow, a story, and where they are kept.
//!
//! - A workflow is `workflows/<kind>/<name>.json` (`workflows/t2i/portrait.json`): a plain name,
//!   and the kind is the task's, never the request's.
//! - A story is `<username>/<theme>/<name>.json`, where `name` is `<base>.<kind>`.
//!
//! A request names things by their parts, never by a path: the path is built here, from names
//! that can't hold a `/` or a `..`.

use pkg::types::error::FormatError;
use serde::{Deserialize, Serialize};

use crate::storage::StoragePath;

/// What a workflow makes: text to image, or image to video.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WorkflowKind {
    T2i,
    I2v,
}

impl WorkflowKind {
    /// how it ends a workflow's name: `portrait.t2i`
    pub fn suffix(self) -> &'static str {
        match self {
            WorkflowKind::T2i => "t2i",
            WorkflowKind::I2v => "i2v",
        }
    }

    fn of_suffix(suffix: &str) -> Option<Self> {
        [WorkflowKind::T2i, WorkflowKind::I2v]
            .into_iter()
            .find(|kind| kind.suffix() == suffix)
    }
}

/// lowercase letters, digits, `_` and `-`: safe in a storage path, and there is no `.`
pub(crate) fn is_plain(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn invalid(what: &str, s: &str) -> FormatError {
    FormatError::InvalidContent(format!(
        "{what} must be lowercase letters, digits, '_' and '-', got {s:?}"
    ))
}

/// A folder that groups workflows, or a user's stories.
///
/// **`presets` is not a theme.** A user's presets live in `<username>/presets/`, and the themes
/// are read off the folders of `<username>/`, so a theme named `presets` would show up as a
/// folder of stories that is not one, and a story written into it would sit among the presets.
/// `try_from` must refuse it (see `planning/presets.md`, step 1).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Theme(pub String);

impl TryFrom<String> for Theme {
    type Error = FormatError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !is_plain(&value) {
            return Err(invalid("a theme", &value));
        }
        // `<username>/presets/` holds the presets, so a theme of that name would be listed among
        // them, and its stories among the presets
        if value == PRESETS_FOLDER {
            return Err(FormatError::InvalidContent(format!(
                "{value:?} is kept for the presets and can't be a theme"
            )));
        }
        Ok(Self(value))
    }
}

/// the folder of a user's presets, next to the themes (the folders of their stories)
pub const PRESETS_FOLDER: &str = "presets";

impl From<Theme> for String {
    fn from(value: Theme) -> String {
        value.0
    }
}

impl std::fmt::Display for Theme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// `<base>.<kind>`, like `portrait.t2i`: the file name without `.json`. Names a workflow, or a
/// story (a story and its video can share a base: `v1.t2i`, `v1.i2v`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct KindedName(pub String);

impl KindedName {
    pub fn kind(&self) -> WorkflowKind {
        let (_, suffix) = self.0.rsplit_once('.').expect("checked when made");
        WorkflowKind::of_suffix(suffix).expect("checked when made")
    }
}

impl TryFrom<String> for KindedName {
    type Error = FormatError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        let ok = value.split_once('.').is_some_and(|(base, suffix)| {
            is_plain(base) && WorkflowKind::of_suffix(suffix).is_some()
        });
        if !ok {
            return Err(FormatError::InvalidContent(format!(
                "a workflow name is <base>.t2i or <base>.i2v, with a base of lowercase letters, digits, '_' and '-', got {value:?}"
            )));
        }
        Ok(Self(value))
    }
}

impl From<KindedName> for String {
    fn from(value: KindedName) -> String {
        value.0
    }
}

impl std::fmt::Display for KindedName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// A workflow of one kind, like `portrait`: `workflows/<kind>/<name>.json`. A task names it, and
/// the kind is the one its arguments have.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WorkflowName(pub String);

impl TryFrom<String> for WorkflowName {
    type Error = FormatError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !is_plain(&value) {
            return Err(invalid("a workflow name", &value));
        }
        Ok(Self(value))
    }
}

impl From<WorkflowName> for String {
    fn from(value: WorkflowName) -> String {
        value.0
    }
}

impl std::fmt::Display for WorkflowName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl WorkflowName {
    /// where the workflows of `kind` are, inside the model storage's root folder
    pub fn folder(kind: WorkflowKind) -> String {
        format!("workflows/{}/", kind.suffix())
    }

    /// `workflows/<kind>/<name>.json`
    pub fn path(&self, kind: WorkflowKind) -> StoragePath {
        StoragePath(format!("{}{}.json", Self::folder(kind), self))
    }

    /// The workflow of `kind` a storage path is, or `None` if it isn't one: a `.json` file directly
    /// in the folder of `kind`, with a plain name.
    pub fn from_path(kind: WorkflowKind, path: &StoragePath) -> Option<Self> {
        let file = path.0.strip_prefix(&Self::folder(kind))?;
        Self::try_from(file.strip_suffix(".json")?.to_string()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(s: &str) -> Result<WorkflowName, serde_json::Error> {
        serde_json::from_value(serde_json::json!(s))
    }

    #[test]
    fn a_workflow_name_builds_its_path_by_kind_and_reads_back() {
        let portrait = name("portrait-2").unwrap();
        assert_eq!(
            portrait.path(WorkflowKind::T2i).0,
            "workflows/t2i/portrait-2.json"
        );
        assert_eq!(
            portrait.path(WorkflowKind::I2v).0,
            "workflows/i2v/portrait-2.json"
        );
        let path = portrait.path(WorkflowKind::I2v);
        assert_eq!(
            WorkflowName::from_path(WorkflowKind::I2v, &path),
            Some(portrait)
        );
        // another kind's folder is not this kind's
        assert_eq!(WorkflowName::from_path(WorkflowKind::T2i, &path), None);
    }

    #[test]
    fn presets_is_not_a_theme() {
        assert!(Theme::try_from("presets".to_string()).is_err());
        assert!(Theme::try_from("presets-2".to_string()).is_ok());
    }

    #[test]
    fn nothing_that_could_leave_the_folder_is_a_workflow_name() {
        for bad in ["", "..", "a/b", "A", "a.b", "a.json", " a", "a\\b", "../x"] {
            assert!(name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_a_json_directly_in_the_folder_is_a_workflow_path() {
        let path = |s: &str| WorkflowName::from_path(WorkflowKind::T2i, &StoragePath(s.into()));
        assert!(path("workflows/t2i/a.json").is_some());
        for bad in [
            "workflows/t2i/a",
            "workflows/t2i/a.txt",
            "workflows/t2i/sub/a.json",
            "workflows/t2i/.json",
            "workflows/t2i/A.json",
            "workflows/a.json",
            "comfyui/workflows/t2i/a.json",
            "workflows/t2i/",
            "",
        ] {
            assert!(path(bad).is_none(), "{bad:?}");
        }
    }
}

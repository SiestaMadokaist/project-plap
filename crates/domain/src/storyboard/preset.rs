//! A preset: a named bundle of what a scene says about its character or look, that is put on a
//! range of scenes at once (`Storyline::apply`). It is kept by its owner as
//! `<username>/presets/<category>/<name>.json`, next to the stories and apart from them. One
//! level of category, no deeper: `characters/zongli`, `background/cybercity`.
//!
//! ```json
//! { "id": { "category": "characters", "name": "zongli" },
//!   "params": { "mc": "zongli genshin impact", "mc:hair": "brown hair" },
//!   "loras": [ { "name": "x.safetensors", "action": "add" },
//!              { "name": "y.safetensors", "action": "remove" } ] }
//! ```

use pkg::{prompt::base::Params, types::error::FormatError};
use serde::{Deserialize, Serialize};

use crate::{errors::DomainError, storyboard::workflow::is_plain};

/// The most LoRA changes a preset holds. A scene holds at most `inference::MAX_LORAS` of them, so
/// a preset may name more than a scene can take (the adds on a scene that is nearly full are
/// refused by `apply`, not here).
pub const MAX_PRESET_LORAS: usize = 20;

/// A preset's name inside its category, the file's name without `.json`: `zongli`. Lowercase
/// letters, digits, `_` and `-`, like a theme's: it ends up in a storage key, so nothing that
/// could leave the folder is accepted. Not unique on its own: `characters/zongli` and
/// `outfits/zongli` are two presets (see [`PresetId`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PresetName(pub String);

impl TryFrom<String> for PresetName {
    type Error = FormatError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !is_plain(&value) {
            return Err(FormatError::InvalidContent(format!(
                "a preset name must be lowercase letters, digits, '_' and '-', got {value:?}"
            )));
        }
        Ok(Self(value))
    }
}

impl From<PresetName> for String {
    fn from(value: PresetName) -> String {
        value.0
    }
}

impl std::fmt::Display for PresetName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// What a preset is filed under: `characters`, `background`. Only a way to group them: it changes
/// nothing about how a preset applies. Lowercase letters, digits, `_` and `-`, like a theme's: it
/// is a folder of a storage key, so nothing that could leave it is accepted.
///
/// A category exists while it has a preset: S3 has no empty folders. A new one is made by saving
/// a preset under it, and the last preset deleted takes it away.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PresetCategory(pub String);

impl TryFrom<String> for PresetCategory {
    type Error = FormatError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !is_plain(&value) {
            return Err(FormatError::InvalidContent(format!(
                "a preset category must be lowercase letters, digits, '_' and '-', got {value:?}"
            )));
        }
        Ok(Self(value))
    }
}

impl From<PresetCategory> for String {
    fn from(value: PresetCategory) -> String {
        value.0
    }
}

impl std::fmt::Display for PresetCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Which preset: its category and its name. The order is the picker's: by category, then name.
/// Moving a preset to another category, or renaming it, is a new id: a write under it and a
/// delete of the old one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PresetId {
    pub category: PresetCategory,
    pub name: PresetName,
}

impl PresetId {
    /// `<category>/<name>.json`: the file, below the owner's `presets/` folder
    pub fn file(&self) -> String {
        format!("{}/{}.json", self.category, self.name)
    }

    /// The preset a `<category>/<name>.json` is, or `None` if it isn't named like one: exactly
    /// two parts (nothing deeper), `.json`, and both parts valid.
    pub fn from_file(file: &str) -> Option<Self> {
        let (category, rest) = file.split_once('/')?;
        let name = rest.strip_suffix(".json")?;
        // a second '/' stays in `name`, which is not plain: nothing deeper is accepted
        Some(Self {
            category: PresetCategory::try_from(category.to_string()).ok()?,
            name: PresetName::try_from(name.to_string()).ok()?,
        })
    }
}

impl std::fmt::Display for PresetId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.category, self.name)
    }
}

/// What a preset does to one LoRA file of a scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoraAction {
    /// put it in the scene's LoRAs; nothing happens if the scene already has it
    Add,
    /// take it out of the scene's LoRAs; nothing happens if the scene doesn't have it
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoraChange {
    /// the file, as the scene names it (`x.safetensors`). Whether the user owns it, or the
    /// workflow takes it, is not asked here: it is asked when the scene is queued, like for a
    /// LoRA picked by hand.
    pub name: String,
    pub action: LoraAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    /// Where it is kept. The path is the authority, as for a story (`Storyline::id`): a write
    /// goes to this id's file.
    pub id: PresetId,
    /// Put on each scene's own params, key by key: a key the scene has is replaced, a key it has
    /// and the preset doesn't is left as it is. **Assumed**, from `Raw::set_params`, which already
    /// works this way; "replace the scene's params" taken as "replace the ones the preset names"
    /// (a preset for one character must not wipe the scene's background).
    #[serde(default)]
    pub params: Params,
    /// In the order they are listed, but each file at most once, so the order carries nothing.
    #[serde(default)]
    pub loras: Vec<LoraChange>,
}

/// Why a preset is not kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresetError {
    /// more than [`MAX_PRESET_LORAS`] changes
    TooManyLoras(usize),
    /// a file named twice (`add` and `remove` of one file would contradict each other)
    DuplicateLora(String),
    /// a change with no file name
    EmptyLora,
}

impl std::fmt::Display for PresetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyLoras(n) => write!(
                f,
                "a preset holds at most {MAX_PRESET_LORAS} LoRA changes, this one has {n}"
            ),
            Self::DuplicateLora(name) => write!(
                f,
                "{name:?} is named twice: a LoRA file can be added or removed once per preset"
            ),
            Self::EmptyLora => write!(f, "a LoRA change needs a file name"),
        }
    }
}

impl From<PresetError> for DomainError {
    fn from(e: PresetError) -> Self {
        DomainError::ValidationError(e.to_string())
    }
}

impl Preset {
    /// What a preset must be to be kept: at most [`MAX_PRESET_LORAS`] changes, none unnamed, no
    /// file twice. Checked when it is written; one that was stored without being checked (by
    /// hand, in S3) is read as it is and refused by `apply` only where it matters.
    pub fn validate(&self) -> Result<(), PresetError> {
        if self.loras.len() > MAX_PRESET_LORAS {
            return Err(PresetError::TooManyLoras(self.loras.len()));
        }
        let mut seen = std::collections::HashSet::new();
        for change in &self.loras {
            if change.name.is_empty() {
                return Err(PresetError::EmptyLora);
            }
            if !seen.insert(change.name.as_str()) {
                return Err(PresetError::DuplicateLora(change.name.clone()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn change(name: &str, action: LoraAction) -> LoraChange {
        LoraChange {
            name: name.into(),
            action,
        }
    }

    fn id(category: &str, name: &str) -> PresetId {
        PresetId {
            category: PresetCategory(category.into()),
            name: PresetName(name.into()),
        }
    }

    fn preset(loras: Vec<LoraChange>) -> Preset {
        Preset {
            id: id("characters", "zongli"),
            params: Params::new(),
            loras,
        }
    }

    #[test]
    fn the_wire_shape_is_the_one_in_the_module_doc() {
        let wire = json!({
            "id": { "category": "characters", "name": "zongli" },
            "params": { "mc": "zongli genshin impact" },
            "loras": [
                { "name": "x.safetensors", "action": "add" },
                { "name": "y.safetensors", "action": "remove" },
            ],
        });
        let read: Preset = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(read.id, id("characters", "zongli"));
        assert_eq!(read.loras[1], change("y.safetensors", LoraAction::Remove));
        assert_eq!(serde_json::to_value(&read).unwrap(), wire);
    }

    #[test]
    fn a_preset_with_no_params_or_loras_is_read() {
        let read: Preset =
            serde_json::from_value(json!({ "id": { "category": "c", "name": "empty" } })).unwrap();
        assert!(read.params.is_empty() && read.loras.is_empty());
    }

    #[test]
    fn nothing_that_could_leave_the_folder_is_a_preset_name() {
        let read = |s: &str| serde_json::from_value::<PresetName>(json!(s));
        assert!(read("zongli-2").is_ok());
        for bad in ["", "..", "a/b", "A", "a.b", "a.json", " a", "a\\b", "../x"] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_same_rule_holds_for_a_category() {
        let read = |s: &str| serde_json::from_value::<PresetCategory>(json!(s));
        assert!(read("characters").is_ok());
        for bad in ["", "..", "a/b", "A", "a.b", "a.json", " a", "a\\b", "../x"] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_id_is_its_file_and_reads_back() {
        let zongli = id("characters", "zongli");
        assert_eq!(zongli.file(), "characters/zongli.json");
        assert_eq!(zongli.to_string(), "characters/zongli");
        assert_eq!(PresetId::from_file("characters/zongli.json"), Some(zongli));
        // one level, a `.json`, valid parts: nothing else is a preset
        for bad in [
            "zongli.json",
            "characters/zongli",
            "characters/zongli.txt",
            "characters/.json",
            "characters/sub/zongli.json",
            "Characters/zongli.json",
            "/zongli.json",
            "",
        ] {
            assert_eq!(PresetId::from_file(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn presets_are_ordered_by_category_then_name() {
        let mut ids = vec![
            id("characters", "zongli"),
            id("background", "cybercity"),
            id("characters", "ayaka"),
        ];
        ids.sort();
        assert_eq!(
            ids,
            [
                id("background", "cybercity"),
                id("characters", "ayaka"),
                id("characters", "zongli"),
            ]
        );
    }

    #[test]
    fn up_to_the_limit_of_loras_is_valid() {
        let loras = (0..MAX_PRESET_LORAS)
            .map(|i| change(&format!("l{i}.safetensors"), LoraAction::Add))
            .collect();
        assert_eq!(preset(loras).validate(), Ok(()));
    }

    #[test]
    fn more_loras_than_the_limit_is_refused() {
        let loras = (0..=MAX_PRESET_LORAS)
            .map(|i| change(&format!("l{i}.safetensors"), LoraAction::Add))
            .collect();
        assert_eq!(
            preset(loras).validate(),
            Err(PresetError::TooManyLoras(MAX_PRESET_LORAS + 1))
        );
    }

    #[test]
    fn a_file_named_twice_is_refused_even_with_two_different_actions() {
        let loras = vec![
            change("x.safetensors", LoraAction::Add),
            change("x.safetensors", LoraAction::Remove),
        ];
        assert_eq!(
            preset(loras).validate(),
            Err(PresetError::DuplicateLora("x.safetensors".into()))
        );
    }

    #[test]
    fn a_change_with_no_file_is_refused() {
        let loras = vec![change("", LoraAction::Add)];
        assert_eq!(preset(loras).validate(), Err(PresetError::EmptyLora));
    }
}

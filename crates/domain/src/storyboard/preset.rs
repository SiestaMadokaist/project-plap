//! A preset: a named bundle of what a scene says about its character or look, that is put on a
//! range of scenes at once (`Storyline::apply`). It is kept by its owner as
//! `<username>/presets/<name>.json`, next to the stories and apart from them.
//!
//! ```json
//! { "name": "zongli",
//!   "params": { "mc": "zongli genshin impact", "mc:hair": "brown hair" },
//!   "loras": [ { "name": "x.safetensors", "action": "add" },
//!              { "name": "y.safetensors", "action": "remove" } ] }
//! ```

use pkg::{prompt::base::Params, types::error::FormatError};
use serde::{Deserialize, Serialize};

use crate::errors::DomainError;

/// The most LoRA changes a preset holds. A scene holds at most `inference::MAX_LORAS` of them, so
/// a preset may name more than a scene can take (the adds on a scene that is nearly full are
/// refused by `apply`, not here).
pub const MAX_PRESET_LORAS: usize = 20;

/// A preset's name, the file's name without `.json`. Lowercase letters, digits, `_` and `-`, like
/// a theme's: it ends up in a storage key, so nothing that could leave the folder is accepted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PresetName(pub String);

impl TryFrom<String> for PresetName {
    type Error = FormatError;
    fn try_from(_value: String) -> Result<Self, Self::Error> {
        todo!("presets: a plain name, by the rule of Theme (workflow::is_plain, to be made pub(crate))")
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

impl PresetName {
    /// `<name>.json`: the preset's file, in the owner's `presets/` folder
    pub fn file(&self) -> String {
        todo!("presets: <name>.json")
    }

    /// The preset a file name (not a path) is, or `None` if it isn't named like one
    pub fn from_file(_file: &str) -> Option<Self> {
        todo!("presets: strip .json, a valid name")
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
    pub name: PresetName,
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
    fn fmt(&self, _f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        todo!("presets: one line each, naming the file or the count")
    }
}

impl From<PresetError> for DomainError {
    fn from(_e: PresetError) -> Self {
        todo!("presets: ValidationError with the message")
    }
}

impl Preset {
    /// What a preset must be to be kept: at most [`MAX_PRESET_LORAS`] changes, none unnamed, no
    /// file twice. Checked when it is written; one that was stored without being checked (by
    /// hand, in S3) is read as it is and refused by `apply` only where it matters.
    pub fn validate(&self) -> Result<(), PresetError> {
        todo!("presets: the three rules of PresetError")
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

    fn preset(loras: Vec<LoraChange>) -> Preset {
        Preset {
            name: PresetName("zongli".into()),
            params: Params::new(),
            loras,
        }
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    fn the_wire_shape_is_the_one_in_the_module_doc() {
        let wire = json!({
            "name": "zongli",
            "params": { "mc": "zongli genshin impact" },
            "loras": [
                { "name": "x.safetensors", "action": "add" },
                { "name": "y.safetensors", "action": "remove" },
            ],
        });
        let read: Preset = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(read.name.0, "zongli");
        assert_eq!(read.loras[1], change("y.safetensors", LoraAction::Remove));
        assert_eq!(serde_json::to_value(&read).unwrap(), wire);
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    fn a_preset_with_no_params_or_loras_is_read() {
        let read: Preset = serde_json::from_value(json!({ "name": "empty" })).unwrap();
        assert!(read.params.is_empty() && read.loras.is_empty());
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    fn nothing_that_could_leave_the_folder_is_a_preset_name() {
        let read = |s: &str| serde_json::from_value::<PresetName>(json!(s));
        assert!(read("zongli-2").is_ok());
        for bad in ["", "..", "a/b", "A", "a.b", "a.json", " a", "a\\b", "../x"] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    fn a_name_is_its_file_and_reads_back() {
        let name = PresetName("zongli".into());
        assert_eq!(name.file(), "zongli.json");
        assert_eq!(PresetName::from_file("zongli.json"), Some(name));
        for bad in ["zongli", "zongli.txt", ".json", "A.json", "a/b.json"] {
            assert_eq!(PresetName::from_file(bad), None, "{bad:?}");
        }
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    fn up_to_the_limit_of_loras_is_valid() {
        let loras = (0..MAX_PRESET_LORAS)
            .map(|i| change(&format!("l{i}.safetensors"), LoraAction::Add))
            .collect();
        assert_eq!(preset(loras).validate(), Ok(()));
    }

    #[test]
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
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
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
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
    #[ignore = "presets: not implemented yet (todo!), see planning/presets.md"]
    fn a_change_with_no_file_is_refused() {
        let loras = vec![change("", LoraAction::Add)];
        assert_eq!(preset(loras).validate(), Err(PresetError::EmptyLora));
    }
}

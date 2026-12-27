//! Models a user saved, to push to a box by name. Only what names the model is kept:
//! **not its download url**, which is signed and expires (`ModelResolver` gets a fresh one when a
//! box asks for the work).

use pkg::{
    civitai::typing::ModelCategory, comfy::workflow::template::Loader, id::InferenceModelId,
};
use serde::{Deserialize, Serialize};

use crate::{commands::transfer::box_filename, user::AllowedModel};

/// Which model, at which vendor. In JSON the vendor is a field beside the vendor's own ids:
/// `{"vendor": "civitai", "version": 1}`. Each vendor names a model its own way, so a new one is a
/// new variant with its own fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "vendor", rename_all = "lowercase")]
pub enum SavedModelId {
    Civitai {
        /// civitai's model **version** id, not the model id
        version: InferenceModelId,
    },
}

impl SavedModelId {
    /// `civitai#<version>`: the table's sort key, under the owner's username.
    pub fn sort_key(&self) -> String {
        match self {
            Self::Civitai { version } => format!("civitai#{version}"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedModel {
    #[serde(flatten)]
    pub id: SavedModelId,
    /// what is shown and clicked; the vendor's text, so never a file name or part of a command
    pub name: String,
    /// the vendor's word for it (`Anima`, `SDXL 1.0`, ...), shown only
    pub base_model: String,
    pub folder: ModelCategory,
    /// the vendor's own name for the file, extension included. **Vendor's text, not safe as a
    /// path** (`box_filename` makes it so). `None` for an entry saved before this was kept:
    /// saving it again fills it
    #[serde(default)]
    pub filename: Option<String>,
    /// which workflows it fits (`anima`, ...), compared with a workflow's model slot. Guessed
    /// from `base_model` and correctable. `None`: not offered to any workflow
    #[serde(default)]
    pub family: Option<String>,
    /// the vendor's web page of the model, to go back to it. `None`: saved before this was kept
    #[serde(default)]
    pub page: Option<String>,
    /// bytes, when the vendor says
    pub size: Option<u64>,
}

/// The family a vendor's base model most likely is: its first word, in lowercase (`Anima` is
/// `anima`), and `ltx` for any LTX. `None` when the vendor says nothing useful.
pub fn family_of(base_model: &str) -> Option<String> {
    let first = base_model.split_whitespace().next()?.to_lowercase();
    if first.starts_with("ltx") {
        return Some("ltx".into());
    }
    (first != "other" && is_family(&first)).then_some(first)
}

/// A plain word: lowercase letters, digits, `.`, `_` and `-`, at most 32.
pub fn is_family(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 32
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
}

impl SavedModel {
    /// The model as a workflow may use it: the file as a box has it, loaded as its folder says.
    /// `None` while its file name or its family is not known.
    pub fn allowed(&self) -> Option<AllowedModel> {
        let loader = match self.folder {
            ModelCategory::Checkpoints => Loader::Checkpoint,
            ModelCategory::DiffusionModels => Loader::Unet,
            ModelCategory::Loras => Loader::Lora,
        };
        Some(AllowedModel {
            file: box_filename(self.filename.as_deref()?),
            loader,
            family: self.family.clone()?,
            saved: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vendor_is_beside_its_ids_and_in_the_sort_key() {
        let json = serde_json::json!({"vendor": "civitai", "version": 12});
        let id: SavedModelId = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(id.sort_key(), "civitai#12");
        assert_eq!(serde_json::to_value(&id).unwrap(), json);
    }

    #[test]
    fn a_family_is_guessed_from_the_base_model() {
        assert_eq!(family_of("Anima").as_deref(), Some("anima"));
        assert_eq!(family_of("LTXV 2.3").as_deref(), Some("ltx"));
        assert_eq!(family_of("SDXL 1.0").as_deref(), Some("sdxl"));
        assert_eq!(family_of("Other"), None);
        assert_eq!(family_of(""), None);
        assert!(!is_family("Anima") && !is_family("a b") && !is_family(&"a".repeat(33)));
    }

    #[test]
    fn a_model_is_usable_once_its_file_and_family_are_known() {
        let mut model = SavedModel {
            id: SavedModelId::Civitai {
                version: InferenceModelId(1),
            },
            name: "A".into(),
            base_model: "Anima".into(),
            folder: ModelCategory::DiffusionModels,
            filename: Some("a/b.safetensors".into()),
            family: None,
            page: None,
            size: None,
        };
        assert!(model.allowed().is_none());
        model.family = Some("anima".into());
        let allowed = model.allowed().unwrap();
        assert_eq!(allowed.file, "a_b.safetensors");
        assert_eq!(allowed.loader, Loader::Unet);
        model.filename = None;
        assert!(model.allowed().is_none());
    }

    #[test]
    fn a_vendor_not_known_is_refused() {
        let json = serde_json::json!({"vendor": "elsewhere", "version": 12});
        assert!(serde_json::from_value::<SavedModelId>(json).is_err());
    }
}

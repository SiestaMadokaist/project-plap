//! Models a user saved, to push to a box by name. Only what names the model is kept:
//! **not its download url**, which is signed and expires (`ModelResolver` gets a fresh one when a
//! box asks for the work).

use pkg::{civitai::typing::ModelCategory, id::InferenceModelId};
use serde::{Deserialize, Serialize};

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
    /// bytes, when the vendor says
    pub size: Option<u64>,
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
    fn a_vendor_not_known_is_refused() {
        let json = serde_json::json!({"vendor": "elsewhere", "version": 12});
        assert!(serde_json::from_value::<SavedModelId>(json).is_err());
    }
}

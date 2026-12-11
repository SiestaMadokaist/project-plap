use pkg::{
    auth::claims::Username,
    comfy::workflow::template::{Loader, ModelSlot},
    types::{crypto::Eth0x, time::Timestamp},
};
use serde::{Deserialize, Serialize};

/// A model a user may run: a file, how it is loaded, and which workflows it fits.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AllowedModel {
    pub file: String,
    pub loader: Loader,
    pub family: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub username: Username,
    /// `None` until the account is activated.
    pub activated_at: Option<Timestamp>,
    pub address: Eth0x,
    pub created_at: Timestamp,
    /// `None` until the first successful login.
    pub last_login: Option<Timestamp>,
    /// The only models this user may run. Kept by hand for now.
    #[serde(default)]
    pub models: Vec<AllowedModel>,
}

impl User {
    /// Whether `file` is one of this user's models, and fits `slot`.
    pub fn may_use(&self, slot: &ModelSlot, file: &str) -> bool {
        self.models
            .iter()
            .any(|m| m.file == file && m.loader == slot.loader && m.family == slot.family)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(file: &str, loader: Loader, family: &str) -> AllowedModel {
        AllowedModel {
            file: file.into(),
            loader,
            family: family.into(),
        }
    }

    fn user(models: Vec<AllowedModel>) -> User {
        User {
            username: Username("alice".into()),
            activated_at: None,
            address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
            created_at: Timestamp(1),
            last_login: None,
            models,
        }
    }

    fn slot(loader: Loader, family: &str) -> ModelSlot {
        ModelSlot {
            slot: "video".into(),
            titles: vec!["Load Checkpoint".into()],
            loader,
            family: family.into(),
        }
    }

    #[test]
    fn a_model_fits_by_file_loader_and_family() {
        let alice = user(vec![
            model("ltx.safetensors", Loader::Checkpoint, "ltx"),
            model("sdxl.safetensors", Loader::Checkpoint, "sdxl"),
        ]);
        let ltx = slot(Loader::Checkpoint, "ltx");
        assert!(alice.may_use(&ltx, "ltx.safetensors"));
        // hers, but another family; the right family, but loaded another way; not hers
        assert!(!alice.may_use(&ltx, "sdxl.safetensors"));
        assert!(!alice.may_use(&slot(Loader::Unet, "ltx"), "ltx.safetensors"));
        assert!(!alice.may_use(&ltx, "other.safetensors"));
    }

    #[test]
    fn a_user_kept_before_models_existed_may_use_none() {
        let stored = serde_json::json!({
            "username": "alice", "activated_at": null, "created_at": 1, "last_login": null,
            "address": "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266",
            "t2i_checkpoint": "old.safetensors"
        });
        let alice: User = serde_json::from_value(stored).unwrap();
        assert!(alice.models.is_empty());
    }
}

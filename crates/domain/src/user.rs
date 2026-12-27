use pkg::{
    auth::claims::Username,
    comfy::workflow::template::{Loader, ModelSlot},
    types::{
        crypto::Eth0x,
        time::{Second, Timestamp},
    },
};
use serde::{Deserialize, Serialize};

use crate::saved_model::SavedModel;

/// A model a user may run: a file, how it is loaded, and which workflows it fits.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AllowedModel {
    pub file: String,
    pub loader: Loader,
    pub family: String,
    /// it is one of the user's saved models, not only one kept on their account by hand
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub saved: bool,
}

/// What an account is for.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// a person making things: the default
    #[default]
    Creator,
    /// a machine that uploads what was made for others: it may take a proof from a file name
    /// @todo
    /// probably need to be removed as worker now is its own table separate from user.
    Worker,
    /// plap-api itself, when it calls a service of ours (the EC2 control plane) as a user
    Api,
}

/// how long a proof is taken from a worker that has no `attribution_ttl` of its own
pub const DEFAULT_ATTRIBUTION_TTL: Second = Second(5 * 60);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub username: Username,
    /// `None` until the account is activated.
    pub activated_at: Option<Timestamp>,
    pub address: Eth0x,
    pub created_at: Timestamp,
    /// `None` until the first successful login.
    pub last_login: Option<Timestamp>,
    /// Kept by hand for now. Accounts made before roles existed are creators.
    #[serde(default)]
    pub role: Role,
    /// Models this user may run besides the ones they saved (`add_saved`). Kept by hand; a LoRA
    /// kept there is not read.
    #[serde(default)]
    pub models: Vec<AllowedModel>,
    /// For a worker: how long after the api made a proof it still takes it. A worker on a machine
    /// that may sit on a file for long (a queue, a slow upload) is trusted with more.
    #[serde(default)]
    pub attribution_ttl: Option<Second>,
    /// The one who owns the project, not a role: the few things that are the owner's alone (the
    /// whole account's AWS bill, `usecases::billing`) ask for this. Kept by hand, in the users
    /// table; absent means no. Anything finer than this is RBAC, which is not wanted yet.
    #[serde(default)]
    pub is_owner: bool,
}

impl User {
    /// how long a proof is taken from this user, if a worker
    pub fn attribution_ttl(&self) -> Second {
        self.attribution_ttl.unwrap_or(DEFAULT_ATTRIBUTION_TTL)
    }

    /// Adds what the user saved to the models kept by hand, once each. An entry that is not yet
    /// usable (`SavedModel::allowed`) is left out.
    pub fn add_saved(&mut self, saved: &[SavedModel]) {
        for model in saved.iter().filter_map(SavedModel::allowed) {
            let same = self.models.iter_mut().find(|m| {
                m.file == model.file && m.loader == model.loader && m.family == model.family
            });
            match same {
                Some(kept) => kept.saved = true,
                None => self.models.push(model),
            }
        }
    }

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
            saved: false,
        }
    }

    fn user(models: Vec<AllowedModel>) -> User {
        User {
            username: Username("alice".into()),
            activated_at: None,
            address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
            created_at: Timestamp(1),
            last_login: None,
            role: Role::default(),
            models,
            attribution_ttl: None,
            is_owner: false,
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

    #[test]
    fn a_user_kept_before_roles_is_a_creator_with_the_default_expiry() {
        let stored = serde_json::json!({
            "username": "alice", "activated_at": null, "created_at": 1, "last_login": null,
            "address": "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266"
        });
        let alice: User = serde_json::from_value(stored).unwrap();
        assert_eq!(alice.role, Role::Creator);
        assert_eq!(alice.attribution_ttl(), DEFAULT_ATTRIBUTION_TTL);
    }

    #[test]
    fn a_worker_may_have_its_own_expiry() {
        let stored = serde_json::json!({
            "username": "ec2-worker", "activated_at": null, "created_at": 1, "last_login": null,
            "address": "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266",
            "role": "worker", "attribution_ttl": 3600
        });
        let worker: User = serde_json::from_value(stored).unwrap();
        assert_eq!(worker.role, Role::Worker);
        assert_eq!(worker.attribution_ttl(), Second(3600));
    }
}

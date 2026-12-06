use pkg::{
    auth::claims::Username,
    types::{crypto::Eth0x, time::Timestamp},
};
use serde::{Deserialize, Serialize};

use crate::storyboard::inference::InferenceArgs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub username: Username,
    /// `None` until the account is activated.
    pub activated_at: Option<Timestamp>,
    pub address: Eth0x,
    pub created_at: Timestamp,
    /// `None` until the first successful login.
    pub last_login: Option<Timestamp>,
    pub t2i_checkpoint: Option<String>,
    pub i2v_checkpoint: Option<String>,
}

impl User {
    /// The checkpoint this user picked for the kind of inference `args` is. `None` when
    /// they picked none, which leaves the one the workflow names.
    pub fn checkpoint_for(&self, args: &InferenceArgs) -> Option<&str> {
        let picked = match args {
            InferenceArgs::Anima(_) => &self.t2i_checkpoint,
            InferenceArgs::LTX(_) => &self.i2v_checkpoint,
        };
        picked.as_deref().filter(|name| !name.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use pkg::types::unit::{Counter, Px};

    use super::*;
    use crate::storyboard::inference::{I2V, T2I};

    fn user(t2i: Option<&str>, i2v: Option<&str>) -> User {
        User {
            username: Username("alice".into()),
            activated_at: None,
            address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
            created_at: Timestamp(1),
            last_login: None,
            t2i_checkpoint: t2i.map(Into::into),
            i2v_checkpoint: i2v.map(Into::into),
        }
    }

    fn t2i() -> InferenceArgs {
        InferenceArgs::Anima(T2I {
            height: Px(1),
            width: Px(1),
            n: Counter(1),
            step: Counter(1),
            image_ref: None,
        })
    }

    fn i2v() -> InferenceArgs {
        InferenceArgs::LTX(I2V {
            duration: pkg::types::time::Second(1),
            fps: Counter(1),
            image_ref: None,
        })
    }

    #[test]
    fn each_kind_of_inference_uses_its_own_checkpoint() {
        let user = user(Some("image.safetensors"), Some("video.safetensors"));
        assert_eq!(user.checkpoint_for(&t2i()), Some("image.safetensors"));
        assert_eq!(user.checkpoint_for(&i2v()), Some("video.safetensors"));
    }

    #[test]
    fn nothing_picked_is_none() {
        let user = user(None, Some(""));
        assert_eq!(user.checkpoint_for(&t2i()), None);
        assert_eq!(user.checkpoint_for(&i2v()), None);
    }
}

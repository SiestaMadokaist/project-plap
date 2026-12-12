use pkg::types::{strings::URL, time::Second, unit};
use serde::{Deserialize, Serialize};

use crate::storyboard::workflow::WorkflowKind;

/// What a generation produces.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Medium {
    Image,
    Video,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "tipe", rename_all = "lowercase")]
pub enum InferenceArgs {
    Anima(T2I),
    LTX(I2V),
}

impl InferenceArgs {
    /// the kind of workflow these arguments are for
    pub fn workflow_kind(&self) -> WorkflowKind {
        match self {
            InferenceArgs::Anima(_) => WorkflowKind::T2i,
            InferenceArgs::LTX(_) => WorkflowKind::I2v,
        }
    }

    pub fn medium(&self) -> Medium {
        match self {
            InferenceArgs::Anima(_) => Medium::Image,
            InferenceArgs::LTX(_) => Medium::Video,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct T2I {
    // default: 1008
    pub height: unit::Px,
    // default: 800
    pub width: unit::Px,
    // default: 1
    pub n: unit::Counter,
    // default: 8
    pub step: unit::Counter,
    // default: none
    pub image_ref: Option<URL>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct I2V {
    // default: 10s
    pub duration: Second,
    // default: 20
    pub fps: unit::Counter,
    // default: none
    pub image_ref: Option<URL>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medium_on_the_wire() {
        assert_eq!(serde_json::to_value(Medium::Image).unwrap(), "image");
        assert_eq!(serde_json::to_value(Medium::Video).unwrap(), "video");
        assert!(serde_json::from_value::<Medium>("audio".into()).is_err());
    }

    #[test]
    fn medium_follows_the_model() {
        let video = InferenceArgs::LTX(I2V {
            duration: Second(10),
            fps: unit::Counter(20),
            image_ref: None,
        });
        assert_eq!(video.medium(), Medium::Video);
        let image = InferenceArgs::Anima(T2I {
            height: unit::Px(1),
            width: unit::Px(1),
            n: unit::Counter(1),
            step: unit::Counter(1),
            image_ref: None,
        });
        assert_eq!(image.medium(), Medium::Image);
    }
}

use pkg::types::{strings::URL, time::Second, unit};
use serde::{Deserialize, Serialize};

use crate::{errors::DomainError, storyboard::workflow::WorkflowKind};

/// What a generation produces.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Medium {
    Image,
    Video,
}

impl Medium {
    /// What a file with this extension is, if it is one we show. Only the extension is trusted.
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "png" | "jpg" | "jpeg" | "webp" => Some(Self::Image),
            "mp4" | "webm" => Some(Self::Video),
            _ => None,
        }
    }

    /// What the file at `path` (or url) is, going by its extension.
    pub fn of_file(path: &str) -> Option<Self> {
        let (_, extension) = path.rsplit_once('.')?;
        Self::from_extension(extension)
    }

    /// the folder the outputs of this kind are stored in, below the day
    pub fn folder(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
        }
    }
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
    /// LoRA files, applied in this order; at most [`MAX_LORAS`]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loras: Vec<String>,
}

/// the most LoRAs a task may ask for
pub const MAX_LORAS: usize = 8;

/// the largest video size a task may ask for
pub const MAX_MEGAPIXELS: f64 = 0.8;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct I2V {
    // default: 10s
    pub duration: Second,
    // default: 20
    pub fps: unit::Counter,
    // default: none
    pub image_ref: Option<URL>,
    /// the image the video ends on, for the workflows that take one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_image_ref: Option<URL>,
    /// size of the video, at most [`MAX_MEGAPIXELS`]; default: the workflow's own
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub megapixels: Option<f64>,
}

impl I2V {
    /// `megapixels`, if it is a size a task may ask for.
    pub fn checked_megapixels(&self) -> Result<Option<f64>, DomainError> {
        match self.megapixels {
            Some(mp) if !(mp > 0.0 && mp <= MAX_MEGAPIXELS) => Err(DomainError::ValidationError(
                format!("megapixels must be above 0 and at most {MAX_MEGAPIXELS}"),
            )),
            other => Ok(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn megapixels_are_optional_and_limited() {
        let i2v = |megapixels| I2V {
            duration: Second(10),
            fps: unit::Counter(20),
            image_ref: None,
            last_image_ref: None,
            megapixels,
        };
        for ok in [None, Some(0.1), Some(MAX_MEGAPIXELS)] {
            assert_eq!(i2v(ok).checked_megapixels().unwrap(), ok);
        }
        for bad in [0.0, -0.4, 0.81, f64::NAN] {
            assert!(i2v(Some(bad)).checked_megapixels().is_err(), "{bad}");
        }
        // what is already queued has no such field
        let old = serde_json::json!({"duration": 10, "fps": 20, "image_ref": null});
        assert_eq!(serde_json::from_value::<I2V>(old).unwrap().megapixels, None);
    }

    #[test]
    fn a_file_is_what_its_extension_says() {
        for (path, medium) in [
            ("a/b.PNG", Some(Medium::Image)),
            ("c.jpeg", Some(Medium::Image)),
            ("c.webp", Some(Medium::Image)),
            ("d.mp4", Some(Medium::Video)),
            ("d.WebM", Some(Medium::Video)),
            ("e.txt", None),
            ("mp4", None),
            ("video/", None),
        ] {
            assert_eq!(Medium::of_file(path), medium, "{path}");
        }
        assert_eq!(Medium::Image.folder(), "image");
        assert_eq!(Medium::Video.folder(), "video");
    }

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
            last_image_ref: None,
            megapixels: None,
        });
        assert_eq!(video.medium(), Medium::Video);
        let image = InferenceArgs::Anima(T2I {
            height: unit::Px(1),
            width: unit::Px(1),
            n: unit::Counter(1),
            step: unit::Counter(1),
            loras: Vec::new(),
        });
        assert_eq!(image.medium(), Medium::Image);
    }
}

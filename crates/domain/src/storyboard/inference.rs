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

/// Why a preset's LoRA changes can't be put on a scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LorasError {
    /// The scene takes no LoRA (it is image-to-video) and the changes add one. Removing one is
    /// not this: a scene that has none has nothing to remove.
    Unsupported,
    /// The scene would end with more than [`MAX_LORAS`]
    TooMany { would_have: usize },
}

impl InferenceArgs {
    /// Puts a preset's LoRA changes on these arguments, in the order given: an `Add` of a file
    /// the scene doesn't have appends it, one it has does nothing; a `Remove` of a file the
    /// scene has takes it out, one it doesn't have does nothing.
    ///
    /// **All or nothing:** on an `Err` the arguments are as they were. The limit is checked
    /// on what the scene would end with, not on the way there. Whether the user owns a file or
    /// the workflow takes it is not checked here: it is, when the scene is queued.
    pub fn apply_loras(
        &mut self,
        changes: &[crate::storyboard::preset::LoraChange],
    ) -> Result<(), LorasError> {
        use crate::storyboard::preset::LoraAction;
        match self {
            // a video has no LoRA to take out, and none to put in
            InferenceArgs::LTX(_) => match changes.iter().any(|c| c.action == LoraAction::Add) {
                true => Err(LorasError::Unsupported),
                false => Ok(()),
            },
            InferenceArgs::Anima(t2i) => {
                // worked out on a copy, so a refusal leaves the scene as it was
                let mut loras = t2i.loras.clone();
                for change in changes {
                    match change.action {
                        LoraAction::Add if !loras.contains(&change.name) => {
                            loras.push(change.name.clone())
                        }
                        LoraAction::Add => {}
                        LoraAction::Remove => loras.retain(|l| l != &change.name),
                    }
                }
                if loras.len() > MAX_LORAS {
                    return Err(LorasError::TooMany {
                        would_have: loras.len(),
                    });
                }
                t2i.loras = loras;
                Ok(())
            }
        }
    }

    /// Takes every LoRA off these arguments. A video has none (for now), so there is nothing to do: not an
    /// error. Gives whether anything was removed.
    pub fn clear_loras(&mut self) -> bool {
        match self {
            InferenceArgs::Anima(t2i) => {
                let had_some = !t2i.loras.is_empty();
                t2i.loras.clear();
                had_some
            }
            InferenceArgs::LTX(_) => false,
        }
    }
}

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
    use crate::storyboard::preset::{LoraAction, LoraChange};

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

    fn image(loras: &[&str]) -> InferenceArgs {
        InferenceArgs::Anima(T2I {
            height: unit::Px(1),
            width: unit::Px(1),
            n: unit::Counter(1),
            step: unit::Counter(1),
            loras: loras.iter().map(|l| l.to_string()).collect(),
        })
    }

    fn video() -> InferenceArgs {
        InferenceArgs::LTX(I2V {
            duration: Second(10),
            fps: unit::Counter(20),
            image_ref: None,
            last_image_ref: None,
            megapixels: None,
        })
    }

    fn loras_of(args: &InferenceArgs) -> Vec<String> {
        match args {
            InferenceArgs::Anima(t2i) => t2i.loras.clone(),
            InferenceArgs::LTX(_) => vec![],
        }
    }

    fn add(name: &str) -> LoraChange {
        LoraChange {
            name: name.into(),
            action: LoraAction::Add,
        }
    }

    fn remove(name: &str) -> LoraChange {
        LoraChange {
            name: name.into(),
            action: LoraAction::Remove,
        }
    }

    #[test]
    fn an_add_puts_a_lora_the_scene_lacks_after_the_ones_it_has() {
        let mut args = image(&["a"]);
        args.apply_loras(&[add("b")]).unwrap();
        assert_eq!(loras_of(&args), ["a", "b"]);
    }

    #[test]
    fn an_add_of_a_lora_the_scene_has_changes_nothing() {
        let mut args = image(&["a", "b"]);
        args.apply_loras(&[add("a")]).unwrap();
        assert_eq!(loras_of(&args), ["a", "b"]);
    }

    #[test]
    fn a_remove_takes_the_lora_out_and_one_it_lacks_is_no_error() {
        let mut args = image(&["a", "b"]);
        args.apply_loras(&[remove("a"), remove("zzz")]).unwrap();
        assert_eq!(loras_of(&args), ["b"]);
    }

    #[test]
    fn the_limit_is_on_what_the_scene_ends_with() {
        // full: 8 adds nothing to a scene that has them all, and a remove makes room for an add
        let full: Vec<String> = (0..MAX_LORAS).map(|i| format!("l{i}")).collect();
        let names: Vec<&str> = full.iter().map(String::as_str).collect();
        let mut args = image(&names);
        assert!(args.apply_loras(&[add("l0")]).is_ok());
        assert!(args.apply_loras(&[remove("l0"), add("new")]).is_ok());
        assert_eq!(loras_of(&args).len(), MAX_LORAS);
        assert_eq!(
            args.apply_loras(&[add("one-more")]),
            Err(LorasError::TooMany {
                would_have: MAX_LORAS + 1
            })
        );
    }

    #[test]
    fn a_refused_change_leaves_the_scene_as_it_was() {
        let mut args = image(&["a"]);
        let too_many: Vec<LoraChange> = (0..MAX_LORAS).map(|i| add(&format!("n{i}"))).collect();
        assert!(args.apply_loras(&too_many).is_err());
        assert_eq!(loras_of(&args), ["a"]);
    }

    #[test]
    fn a_video_takes_no_lora_but_has_none_to_remove() {
        let mut args = video();
        assert_eq!(args.apply_loras(&[add("a")]), Err(LorasError::Unsupported));
        assert_eq!(args.apply_loras(&[remove("a")]), Ok(()));
    }

    #[test]
    fn clearing_takes_every_lora_off_and_says_so() {
        let mut args = image(&["a", "b"]);
        assert!(args.clear_loras());
        assert!(loras_of(&args).is_empty());
    }

    #[test]
    fn clearing_a_scene_with_none_changes_nothing_and_says_so() {
        assert!(!image(&[]).clear_loras());
        // a video has none, and that is no error
        assert!(!video().clear_loras());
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

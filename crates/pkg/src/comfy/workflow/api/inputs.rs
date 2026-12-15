use serde::{Deserialize, Serialize};

use crate::types::unit::Px;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UnetLoader {
    pub unet_name: String,
    weight_dtype: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ClipLoader {
    clip_name: String,
    #[serde(rename = "type")]
    tipe: String,
    device: String,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
struct Clip(String, i32);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ClipTextEncode {
    pub text: String,
    clip: Clip,
}
/// `[node id, output index]`: an input fed by another node.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Link(pub String, pub i32);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct KSampler {
    pub seed: u64,
    pub steps: i32,
    pub positive: Link,
    // everything we don't set, kept as it is
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct EmptySD3LatentImage {
    pub width: Px,
    pub height: Px,
    pub batch_size: u8,
}

/// A node that loads a model file by `ckpt_name` (`CheckpointLoaderSimple`,
/// `LTXVAudioVAELoader`, `LTXAVTextEncoderLoader`): all of them name the same checkpoint
/// in an LTX workflow.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CkptName {
    pub ckpt_name: String,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

/// where `SaveVideo` saves to: `filename_prefix` is a folder and the start of the file name.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SaveVideo {
    pub filename_prefix: String,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

/// `image` is a file name in ComfyUI's input folder.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LoadImage {
    pub image: String,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

/// Scales the input image to `megapixels` in total, keeping its ratio: that sets the video's size.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ImageScaleToTotalPixels {
    pub megapixels: serde_json::Value,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

/// A number, or a link to the node that computes it.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PrimitiveInt {
    pub value: serde_json::Value,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PrimitiveString {
    pub value: String,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RandomNoise {
    pub noise_seed: u64,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

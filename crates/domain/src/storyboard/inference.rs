use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub enum InferenceArgs {
    Image(ImagePrompt),
    Video(VideoPrompt),
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ImagePrompt {}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct VideoPrompt {}

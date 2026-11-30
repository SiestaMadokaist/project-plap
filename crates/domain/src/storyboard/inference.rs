use pkg::types::{strings::URL, time::Second, unit};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "tipe", rename_all = "lowercase")]
pub enum InferenceArgs {
    Anima(T2I),
    LTX(I2V),
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct T2I {
    pub height: unit::Px,
    pub width: unit::Px,
    pub checkpoint: String,
    pub n: unit::Counter,
    pub step: unit::Counter,
    pub image_ref: Option<URL>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct I2V {
    pub duration: Second,
    pub fps: unit::Counter,
    pub image_ref: Option<URL>,
}

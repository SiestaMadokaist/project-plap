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

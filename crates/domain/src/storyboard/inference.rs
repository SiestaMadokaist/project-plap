use pkg::{
    comfy::workflow::info::WorkflowId,
    types::{strings::URL, unit},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "tipe", rename_all = "lowercase")]
pub enum InferenceArgs {
    Anima(T2I),
    LTX(I2V),
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct T2I {
    pub workflow_id: WorkflowId,
    pub height: unit::Px,
    pub width: unit::Px,
    pub step: unit::Index1,
    pub checkpoint: String,
    pub n: u32,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct I2V {
    pub workflow_id: WorkflowId,
    pub frame0: URL,
}

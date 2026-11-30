use pkg::prompt::{base::Params, evaluated::Evaluated, raw::Raw};
use serde::{Deserialize, Serialize};

use crate::storyboard::inference::InferenceArgs;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Draft {
    pub raw: Raw,
    pub evaluated: Option<Evaluated>,
    pub args: InferenceArgs,
}

impl Draft {
    pub fn set_params(&mut self, params: &Params) {
        self.raw.set_params(params);
    }
}

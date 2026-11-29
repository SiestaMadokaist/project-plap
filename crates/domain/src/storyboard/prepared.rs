use pkg::prompt::evaluated::Evaluated;
use serde::{Deserialize, Serialize};

use crate::storyboard::inference::InferenceArgs;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Prepared {
    pub evaluated: Evaluated,
    pub args: InferenceArgs,
}

use pkg::prompt::evaluated::Evaluated;
use serde::{Deserialize, Serialize};

use crate::{storage::StoragePath, storyboard::inference::InferenceArgs};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Prepared {
    pub wf_path: Option<StoragePath>,
    // default: ""
    pub checkpoint: String,
    pub evaluated: Evaluated,
    pub args: InferenceArgs,
}

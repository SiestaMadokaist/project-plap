use std::collections::BTreeMap;

use pkg::prompt::evaluated::Evaluated;
use serde::{Deserialize, Serialize};

use crate::{storage::StoragePath, storyboard::inference::InferenceArgs};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Prepared {
    pub wf_path: Option<StoragePath>,
    /// the model picked for each model slot of the workflow, by slot name
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    pub evaluated: Evaluated,
    pub args: InferenceArgs,
}

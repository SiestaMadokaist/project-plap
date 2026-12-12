use std::collections::BTreeMap;

use pkg::prompt::evaluated::Evaluated;
use serde::{Deserialize, Serialize};

use crate::storyboard::{inference::InferenceArgs, workflow::WorkflowName};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Prepared {
    /// the workflow to run, of the kind the arguments are for: it has the model slots `models` picks for
    #[serde(default)]
    pub workflow: Option<WorkflowName>,
    /// the model picked for each model slot of the workflow, by slot name
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    pub evaluated: Evaluated,
    pub args: InferenceArgs,
}

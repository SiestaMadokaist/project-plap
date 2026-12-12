use std::collections::BTreeMap;

use pkg::prompt::evaluated::Evaluated;
use serde::{Deserialize, Serialize};

use crate::storyboard::{inference::InferenceArgs, workflow::WorkflowName};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Prepared {
    /// the workflow to run, of the kind the arguments are for: it has the model slots `models` picks for
    #[serde(default)]
    pub workflow: Option<WorkflowName>,
    /// What an i2v video is saved as (`<username>-<time>-<mac>`): the proof that its user asked
    /// for it, set by the api whatever a request says. See `pkg::auth::attribution`.
    #[serde(default)]
    pub output_stem: Option<String>,
    /// the model picked for each model slot of the workflow, by slot name
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    pub evaluated: Evaluated,
    pub args: InferenceArgs,
}

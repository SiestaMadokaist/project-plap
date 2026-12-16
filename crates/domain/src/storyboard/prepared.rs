use std::collections::BTreeMap;

use pkg::prompt::{base::Compiled, evaluated::Evaluated};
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
    #[serde(default)]
    pub keyword: Compiled,
    pub args: InferenceArgs,
}

impl Prepared {
    pub fn to_submit(&self) -> String {
        let s1 = self.evaluated.finalized().0.as_str();
        let s2 = self.keyword.0.as_str();
        [s1, s2].join("\n").trim().to_string()
    }
}

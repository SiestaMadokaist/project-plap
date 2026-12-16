use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Default, Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
pub struct Compiled(pub String);
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
pub struct VarName(pub String);
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
pub struct VarValue(pub String);

impl VarValue {
    /// Marks a param that has no value yet. Only this exact string counts, and an
    /// empty string is a real value.
    pub const UNSET: &'static str = "###";

    pub fn unset() -> VarValue {
        VarValue(Self::UNSET.to_string())
    }

    pub fn is_unset(&self) -> bool {
        self.0 == Self::UNSET
    }
}

pub type Params = HashMap<VarName, VarValue>;

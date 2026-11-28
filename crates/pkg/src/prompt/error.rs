use crate::prompt::base::VarName;

#[derive(Debug, Clone)]
pub enum PromptError {
    MissingVariable(VarName),
    InvalidVariable(String),
}

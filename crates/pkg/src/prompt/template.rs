use serde::{Deserialize, Serialize};

use crate::prompt::base::VarName;

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
pub struct Template(pub String);
impl Template {
    /**
     * returns every #(name) found here, where name is alphanumeric + ':'
     */
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> + '_ {
        self.0
            .split("#(")
            .skip(1) // text before the first "#("
            .filter_map(|segment| segment.split_once(')'))
            .map(|(name, _)| name)
            .filter(|name| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == ':')
            })
    }

    pub(crate) fn varnames(&self) -> impl Iterator<Item = VarName> + '_ {
        let keys = self.keys();
        keys.into_iter().map(|x| VarName(x.to_string()))
    }
}

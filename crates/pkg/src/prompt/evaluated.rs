use crate::prompt::base::Compiled;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Evaluated {
    pub original: Compiled,
    pub refined: Option<Compiled>,
}

impl Evaluated {
    pub fn new(c: Compiled) -> Evaluated {
        Evaluated {
            original: c,
            refined: None,
        }
    }

    pub fn refined(&self, r: Compiled) -> Evaluated {
        Evaluated {
            original: self.original.clone(),
            refined: Some(r),
        }
    }

    pub fn finalized(&self) -> &Compiled {
        match &self.refined {
            Some(r) => r,
            None => &self.original,
        }
    }
}

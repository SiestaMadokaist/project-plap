use serde::{Deserialize, Serialize};

use crate::storyboard::prepared::Prepared;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InferenceBatch {
    pub tasks: Vec<Prepared>,
}

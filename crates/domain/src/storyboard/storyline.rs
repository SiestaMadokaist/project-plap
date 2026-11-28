use pkg::{id_type, prompt::base::Params, types::unit};
use serde::{Deserialize, Serialize};

use crate::{
    commands::inference::{InferenceConfig, Inferrable},
    storyboard::{draft::Draft, preset::Preset},
};

id_type!(StoryTemplateId);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Storyline {
    pub id: StoryTemplateId,
    pub scenes: Vec<Draft>,
    pub params: Params,
}

pub struct ApplyRange {
    from: unit::Index1,
    to: unit::Index1,
}

impl Storyline {
    pub fn id(&self) -> &StoryTemplateId {
        &self.id
    }

    // todo
    pub fn apply(&mut self, preset: Preset, range: ApplyRange) -> &Storyline {
        let scenes = &mut self.scenes;
        let lowerbound: unit::Index1 = (unit::INDEX_FIRST, range.from);
    }
}

#[cfg(test)]
mod tests {}

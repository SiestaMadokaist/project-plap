use std::collections::BTreeMap;

use pkg::{
    id_type,
    prompt::base::Params,
    types::{
        range::{RangeError, RangeSlice},
        unit,
    },
};
use serde::{Deserialize, Serialize};

use crate::{
    storage::StoragePath,
    storyboard::{draft::Draft, preset::Preset},
};

id_type!(StorylineId);

/// What a storyline generates. Chosen when it's created and never changed.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StorylineType {
    #[default]
    T2I,
    I2V,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Storyline {
    pub id: StorylineId,
    /// storylines saved before this field existed are text-to-image
    #[serde(default)]
    pub tipe: StorylineType,
    /// the model picked for each model slot of the workflow, by slot name
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    pub wf_path: Option<StoragePath>,
    pub scenes: Vec<Draft>,
    pub params: Params,
}

impl Storyline {
    pub fn id(&self) -> &StorylineId {
        &self.id
    }

    pub fn apply(&mut self, preset: Preset, range: RangeSlice) -> Result<(), RangeError> {
        let scenes = &mut self.scenes;
        let size = unit::Index1(scenes.len() as i32);
        let lowerbound = range.from().idx();
        let upperbound = range.to().idx();
        if !range.can_slice(&size)? {
            return Err(RangeError::Overflow(size, range.to()));
        }
        let targets = &mut scenes[lowerbound..=upperbound];
        for t in targets {
            let p = preset.params();
            let _: () = t.set_params(p);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pkg::{
        prompt::base::{Params, VarName, VarValue},
        types::{
            range::{RangeError, RangeSlice},
            unit::Index1,
        },
    };
    use serde_json::json;

    use crate::storyboard::{
        draft::Draft,
        preset::{Preset, PresetId},
        storyline::{Storyline, StorylineId, StorylineType},
    };

    const SCENES: usize = 10;

    fn storyline() -> Storyline {
        let scene: Draft = serde_json::from_value(json!({
            "raw": { "content": "%(x)", "params": {} },
            "evaluated": null,
            "args": {
                "tipe": "anima",
                "workflow_id": "workflow",
                "height": 1,
                "width": 1,
                "step": 1,
                "checkpoint": "checkpoint",
                "n": 1,
            },
        }))
        .expect("invalid draft fixture");

        Storyline {
            tipe: StorylineType::T2I,
            models: Default::default(),
            wf_path: None,
            id: StorylineId("story".to_string()),
            scenes: vec![scene; SCENES],
            params: Params::new(),
        }
    }

    fn preset() -> Preset {
        let params = Params::from([(VarName("x".to_string()), VarValue("1".to_string()))]);
        Preset::new(PresetId("preset".to_string()), params)
    }

    fn range(from: i32, to: i32) -> RangeSlice {
        RangeSlice::new(Index1(from), Index1(to))
    }

    /// 0-based indices of the scenes that received the preset
    fn applied(story: &Storyline) -> Vec<usize> {
        story
            .scenes
            .iter()
            .enumerate()
            .filter(|(_, scene)| {
                let params = &scene.raw.params;
                let value = params.get(&VarName("x".into()));
                value.map(|x| x == &VarValue("1".into())).unwrap_or(false)
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn assert_applies(from: i32, to: i32, expected: &[usize]) {
        let mut story = storyline();
        let result = story.apply(preset(), range(from, to));
        assert!(result.is_ok(), "range {from}..{to} was rejected");
        assert_eq!(applied(&story), expected, "range {from}..{to}");
    }

    #[test]
    fn apply_full_range() {
        assert_applies(1, 10, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
    }

    #[test]
    fn apply_middle_range() {
        assert_applies(3, 5, &[2, 3, 4]);
    }

    #[test]
    fn apply_only_lowerbound() {
        assert_applies(1, 1, &[0]);
    }

    #[test]
    fn apply_only_upperbound() {
        assert_applies(10, 10, &[9]);
    }

    #[test]
    fn apply_below_lowerbound_is_underflow() {
        let mut story = storyline();
        let result = story.apply(preset(), range(0, 5));
        assert!(matches!(
            result,
            Err(RangeError::Underflow(Index1(1), Index1(0)))
        ));
        assert!(applied(&story).is_empty());
    }

    #[test]
    fn apply_above_upperbound_is_overflow() {
        let mut story = storyline();
        let result = story.apply(preset(), range(5, 11));
        assert!(matches!(
            result,
            Err(RangeError::Overflow(Index1(10), Index1(11)))
        ));
        assert!(applied(&story).is_empty());
    }
}

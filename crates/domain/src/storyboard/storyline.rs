use pkg::{
    id_type,
    prompt::base::Params,
    types::{
        range::{Range, RangeError},
        unit,
    },
};
use serde::{Deserialize, Serialize};

use crate::{
    // commands::inference::{},
    storyboard::{draft::Draft, preset::Preset},
};

id_type!(StoryTemplateId);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Storyline {
    pub id: StoryTemplateId,
    pub scenes: Vec<Draft>,
    pub params: Params,
}

impl Storyline {
    pub fn id(&self) -> &StoryTemplateId {
        &self.id
    }

    // todo
    pub fn apply(&mut self, preset: Preset, range: Range) -> Result<(), RangeError> {
        let mut scenes = self.scenes.clone();
        let size: unit::Index0 = scenes.len().into();
        if range.can_slice(&unit::Index1::from(size))? {
            let targets = &mut scenes[range.from().idx()..range.to().idx()];
            for t in targets {
                let _: () = t.set_params(preset.params());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pkg::{
        prompt::base::{Params, VarName, VarValue},
        types::{
            range::{Range, RangeError},
            unit::Index1,
        },
    };
    use serde_json::json;

    use crate::storyboard::{
        draft::Draft,
        preset::{Preset, PresetId},
        storyline::{StoryTemplateId, Storyline},
    };

    const SCENES: usize = 10;

    fn storyline() -> Storyline {
        let scene: Draft = serde_json::from_value(json!({
            "raw": { "content": "%(x)", "params": {} },
            "evaluated": null,
            "args": { "Image": {} },
        }))
        .expect("invalid draft fixture");

        Storyline {
            id: StoryTemplateId("story".to_string()),
            scenes: vec![scene; SCENES],
            params: Params::new(),
        }
    }

    fn preset() -> Preset {
        let params = Params::from([(VarName("x".to_string()), VarValue("1".to_string()))]);
        Preset::new(PresetId("preset".to_string()), params)
    }

    fn range(from: i32, to: i32) -> Range {
        Range::new(Index1(from), Index1(to))
    }

    /// 0-based indices of the scenes that received the preset
    fn applied(story: &Storyline) -> Vec<usize> {
        story
            .scenes
            .iter()
            .enumerate()
            .filter(|(_, scene)| {
                let value = serde_json::to_value(scene).expect("cannot serialize draft");
                value["raw"]["params"]["x"] == "1"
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

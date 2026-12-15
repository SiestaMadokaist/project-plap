use std::collections::BTreeMap;

use pkg::{
    prompt::base::Params,
    types::{
        range::{RangeError, RangeSlice},
        unit,
    },
};
use serde::{Deserialize, Serialize};

use crate::storyboard::{
    draft::Draft,
    preset::Preset,
    workflow::{KindedName, Theme, WorkflowKind, WorkflowName},
};

/// Where a story is kept, below its owner's folder: `<theme>/<name>.json`. The kind in the name
/// is the story's own (`StorylineType`), so `v1.t2i` and `v1.i2v` are two stories of one theme.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StorylineId {
    pub theme: Theme,
    pub name: KindedName,
}

impl StorylineId {
    pub fn kind(&self) -> WorkflowKind {
        self.name.kind()
    }

    /// `<theme>/<name>.json`
    pub fn file(&self) -> String {
        format!("{}/{}.json", self.theme, self.name)
    }

    /// The story a `<theme>/<name>.json` is, or `None` if it isn't named like one.
    pub fn from_file(file: &str) -> Option<Self> {
        let (theme, name) = file.split_once('/')?;
        Some(Self {
            theme: Theme::try_from(theme.to_string()).ok()?,
            name: KindedName::try_from(name.strip_suffix(".json")?.to_string()).ok()?,
        })
    }
}

impl std::fmt::Display for StorylineId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.theme, self.name)
    }
}

/// What a storyline generates. Chosen when it's created and never changed.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StorylineType {
    #[default]
    T2I,
    I2V,
}

impl StorylineType {
    /// the kind its id and its workflow have
    pub fn kind(self) -> WorkflowKind {
        match self {
            StorylineType::T2I => WorkflowKind::T2i,
            StorylineType::I2V => WorkflowKind::I2v,
        }
    }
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
    #[serde(default)]
    pub workflow: Option<WorkflowName>,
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
        workflow::WorkflowKind,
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
            workflow: None,
            id: StorylineId::from_file("beach/story.t2i.json").unwrap(),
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

    #[test]
    fn an_id_is_a_theme_and_a_kinded_name_and_is_kept_as_a_file() {
        let id = StorylineId::from_file("beach-vacation/v1.i2v.json").unwrap();
        assert_eq!(id.file(), "beach-vacation/v1.i2v.json");
        assert_eq!(id.kind(), WorkflowKind::I2v);
        assert_eq!(id.to_string(), "beach-vacation/v1.i2v");
        let wire = serde_json::to_value(&id).unwrap();
        assert_eq!(
            wire,
            serde_json::json!({"theme": "beach-vacation", "name": "v1.i2v"})
        );
        assert_eq!(serde_json::from_value::<StorylineId>(wire).unwrap(), id);
        for bad in [
            "v1.t2i.json",
            "beach/v1.t2i",
            "beach/sub/v1.t2i.json",
            "Beach/v1.t2i.json",
            "../v1.t2i.json",
            "beach/v1.json",
            "",
        ] {
            assert!(StorylineId::from_file(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn a_storyline_type_has_its_kind() {
        assert_eq!(StorylineType::T2I.kind(), WorkflowKind::T2i);
        assert_eq!(StorylineType::I2V.kind(), WorkflowKind::I2v);
    }
}

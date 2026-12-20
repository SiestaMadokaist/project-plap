use std::collections::BTreeMap;

use pkg::{
    prompt::base::Params,
    types::{
        range::{RangeError, RangeSlice},
        unit::Index1,
    },
};
use serde::{Deserialize, Serialize};

use crate::storyboard::{
    draft::Draft,
    inference::LorasError,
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

    /// Puts `preset` on scenes `range` (1-based, both ends included).
    ///
    /// - params: each key of the preset replaces the scene's own value of it (see `Preset::params`);
    /// - LoRAs: the changes are put on each scene's arguments, in order (`InferenceArgs::apply_loras`).
    ///
    /// **All or nothing.** The range is checked, and the LoRA changes are tried on every scene of
    /// it, before a scene is touched: an `Err` leaves the whole storyline as it was. The first scene
    /// that refuses is the one named.
    ///
    /// What was evaluated or refined from the old params is stale after this; the caller
    /// evaluates the scenes again (the frontend's `Doc` does). Nothing here is async or does I/O.
    pub fn apply(&mut self, preset: &Preset, range: RangeSlice) -> Result<(), ApplyError> {
        self.check(&range)?;
        let (from, to) = (range.from().idx(), range.to().idx());
        // every scene's LoRAs are worked out first, on copies: nothing is touched until all of
        // them have said yes
        let mut args = Vec::with_capacity(to - from + 1);
        for (i, scene) in self.scenes[from..=to].iter().enumerate() {
            let mut tried = scene.args.clone();
            tried
                .apply_loras(&preset.loras)
                .map_err(|why| ApplyError::Loras {
                    scene: Index1((from + i) as i32 + 1),
                    why,
                })?;
            args.push(tried);
        }
        for (scene, args) in self.scenes[from..=to].iter_mut().zip(args) {
            scene.set_params(&preset.params);
            scene.args = args;
        }
        Ok(())
    }

    /// whether `range` is inside the scenes
    fn check(&self, range: &RangeSlice) -> Result<(), RangeError> {
        range.can_slice(&Index1(self.scenes.len() as i32))?;
        Ok(())
    }
}

impl Storyline {
    /// Takes every LoRA off scenes `range` (1-based, both ends included), and gives how many of
    /// them had some: for the note the page shows. Videos in the range have none and are skipped,
    /// not refused.
    ///
    /// The only way it fails is a range that is not inside the storyline, and then nothing is
    /// touched. Nothing else can refuse, so there is no all-or-nothing to speak of. Shares its
    /// range check with `apply`.
    pub fn clear_loras(&mut self, range: RangeSlice) -> Result<usize, RangeError> {
        self.check(&range)?;
        let (from, to) = (range.from().idx(), range.to().idx());
        Ok(self.scenes[from..=to]
            .iter_mut()
            .map(|scene| scene.args.clear_loras())
            .filter(|had_some| *had_some)
            .count())
    }
}

/// Why a preset was not put on a range of scenes.
#[derive(Debug)]
pub enum ApplyError {
    /// the range is not inside the storyline
    Range(RangeError),
    /// the preset's LoRAs can't go on this scene
    Loras { scene: Index1, why: LorasError },
}

impl From<RangeError> for ApplyError {
    fn from(e: RangeError) -> Self {
        ApplyError::Range(e)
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
        inference::{InferenceArgs, LorasError, MAX_LORAS},
        preset::{LoraAction, LoraChange, Preset, PresetCategory, PresetId, PresetName},
        storyline::ApplyError,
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
        Preset {
            id: PresetId {
                category: PresetCategory("characters".to_string()),
                name: PresetName("preset".to_string()),
            },
            params,
            loras: vec![],
        }
    }

    fn with_loras(loras: Vec<LoraChange>) -> Preset {
        Preset { loras, ..preset() }
    }

    fn add(name: &str) -> LoraChange {
        LoraChange {
            name: name.into(),
            action: LoraAction::Add,
        }
    }

    fn loras_of(story: &Storyline, scene: usize) -> Vec<String> {
        match &story.scenes[scene].args {
            InferenceArgs::Anima(t2i) => t2i.loras.clone(),
            InferenceArgs::LTX(_) => vec![],
        }
    }

    fn one_scene_full(story: &mut Storyline, scene: usize) {
        if let InferenceArgs::Anima(t2i) = &mut story.scenes[scene].args {
            t2i.loras = (0..MAX_LORAS).map(|i| format!("l{i}")).collect();
        }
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
        let result = story.apply(&preset(), range(from, to));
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
        let result = story.apply(&preset(), range(0, 5));
        assert!(matches!(
            result,
            Err(ApplyError::Range(RangeError::Underflow(
                Index1(1),
                Index1(0)
            )))
        ));
        assert!(applied(&story).is_empty());
    }

    #[test]
    fn apply_above_upperbound_is_overflow() {
        let mut story = storyline();
        let result = story.apply(&preset(), range(5, 11));
        assert!(matches!(
            result,
            Err(ApplyError::Range(RangeError::Overflow(
                Index1(10),
                Index1(11)
            )))
        ));
        assert!(applied(&story).is_empty());
    }

    #[test]
    fn the_preset_replaces_its_keys_and_leaves_the_scenes_other_params() {
        let mut story = storyline();
        story.scenes[0]
            .raw
            .params
            .insert(VarName("x".into()), VarValue("old".into()));
        story.scenes[0]
            .raw
            .params
            .insert(VarName("background".into()), VarValue("beach".into()));
        story.apply(&preset(), range(1, 1)).unwrap();
        let params = &story.scenes[0].raw.params;
        assert_eq!(params[&VarName("x".into())], VarValue("1".into()));
        assert_eq!(
            params[&VarName("background".into())],
            VarValue("beach".into())
        );
    }

    #[test]
    fn the_loras_go_on_every_scene_of_the_range_and_only_there() {
        let mut story = storyline();
        story
            .apply(&with_loras(vec![add("x.safetensors")]), range(2, 3))
            .unwrap();
        for scene in 0..SCENES {
            let expected: &[&str] = if scene == 1 || scene == 2 {
                &["x.safetensors"]
            } else {
                &[]
            };
            assert_eq!(loras_of(&story, scene), expected, "scene {}", scene + 1);
        }
    }

    #[test]
    fn one_scene_that_refuses_the_loras_leaves_the_whole_storyline_as_it_was() {
        let mut story = storyline();
        // scene 3 is already full: the add would make 9
        one_scene_full(&mut story, 2);
        let result = story.apply(&with_loras(vec![add("new")]), range(1, 5));
        match result {
            Err(ApplyError::Loras { scene, why }) => {
                assert_eq!(scene, Index1(3));
                assert_eq!(
                    why,
                    LorasError::TooMany {
                        would_have: MAX_LORAS + 1
                    }
                );
            }
            other => panic!("{other:?}"),
        }
        // not even the scenes before it, nor the params
        assert!(applied(&story).is_empty());
        assert!(loras_of(&story, 0).is_empty());
    }

    #[test]
    fn clearing_empties_the_range_only_and_counts_the_scenes_that_had_loras() {
        let mut story = storyline();
        for scene in [0, 2, 3] {
            if let InferenceArgs::Anima(t2i) = &mut story.scenes[scene].args {
                t2i.loras = vec!["a".into(), "b".into()];
            }
        }
        // scenes 2..=4 (1-based): scene 3 and 4 had some, scene 2 had none
        assert_eq!(story.clear_loras(range(2, 4)).unwrap(), 2);
        assert_eq!(loras_of(&story, 0), ["a", "b"]);
        for scene in 1..=3 {
            assert!(loras_of(&story, scene).is_empty(), "scene {}", scene + 1);
        }
    }

    #[test]
    fn clearing_outside_the_storyline_is_refused_and_touches_nothing() {
        let mut story = storyline();
        one_scene_full(&mut story, 0);
        assert!(matches!(
            story.clear_loras(range(5, 11)),
            Err(RangeError::Overflow(Index1(10), Index1(11)))
        ));
        assert!(matches!(
            story.clear_loras(range(0, 5)),
            Err(RangeError::Underflow(Index1(1), Index1(0)))
        ));
        assert_eq!(loras_of(&story, 0).len(), MAX_LORAS);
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

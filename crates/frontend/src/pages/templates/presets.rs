//! Presets on the storyboard page: making and keeping them, and putting one on a range of scenes.
//!
//! Nothing here is mounted yet (see `planning/presets.md`, step 6): `StorylineView` gets
//! `<ApplyPreset>` next to `<QueueRange>`, and the page gets `<PresetPanel>`.
//!
//! A preset is **copied** onto the scenes, not linked: editing or deleting it later changes no
//! story, and a story keeps working when the preset is gone.

use domain::storyboard::preset::{LoraAction, Preset, PresetName};
use leptos::prelude::*;
use pkg::types::range::RangeSlice;

use super::{models::UserModels, Doc, ParamRow};
use crate::api::preset::PresetApi;

/// The user's presets and the one being edited: signals, and the trips to the API. Like
/// `Library` is for stories. Made while the page is built.
#[derive(Clone, Copy)]
pub(super) struct Presets {
    #[allow(dead_code)] // skeleton: the calls are todo!
    api: StoredValue<PresetApi>,
    /// the names on the server, sorted by name (the server sorts)
    pub names: RwSignal<Vec<PresetName>>,
    /// the one picked, in the editor and in `ApplyPreset`
    pub selected: RwSignal<Option<PresetName>>,
    /// the picked one as the server has it, `None` until it has been read
    pub loaded: RwSignal<Option<Preset>>,
    /// the last list, read, save or delete error
    pub error: RwSignal<Option<String>>,
}

#[allow(dead_code)] // skeleton: nothing calls them until the page is wired
impl Presets {
    /// Must be called while the page is being built.
    pub fn new(_api: PresetApi) -> Self {
        todo!("presets: the signals, empty")
    }

    /// Lists the names again. Run once when the page opens, and after a save or a delete.
    pub fn refresh(&self) {
        todo!("presets: spawn_local api.list -> names, error")
    }

    /// Picks `name` and reads it into `loaded`. A read that comes back after another pick is
    /// dropped, as `Library::open` does.
    pub fn open(&self, _name: Option<PresetName>) {
        todo!("presets: selected, api.read -> loaded, error")
    }

    /// Keeps `preset` (a new one, or a changed one), then refreshes the names. A renamed preset
    /// is a save under the new name and a delete of the old: `old` is that one.
    pub fn save(&self, _preset: Preset, _old: Option<PresetName>) {
        todo!("presets: api.write, then api.delete(old) if the name changed, refresh")
    }

    pub fn delete(&self, _name: PresetName) {
        todo!("presets: api.delete, refresh, clear selected and loaded if it was them")
    }
}

/// One LoRA change being edited: a file and what to do with it.
#[derive(Clone, Copy)]
pub(super) struct LoraRow {
    /// unique, like `ParamRow::id`
    pub id: usize,
    pub file: RwSignal<String>,
    pub action: RwSignal<LoraAction>,
}

/// A preset while it is being edited: the name, the params as rows (they keep their order and
/// may be half typed, like the scene's), and the LoRA changes. `to_preset` is what is saved.
#[derive(Clone)]
pub(super) struct PresetForm {
    pub name: RwSignal<String>,
    pub params: RwSignal<Vec<ParamRow>>,
    pub loras: RwSignal<Vec<LoraRow>>,
}

#[allow(dead_code)] // skeleton: nothing calls them until the page is wired
impl PresetForm {
    /// an empty form, for a new preset
    pub fn blank() -> Self {
        todo!("presets: empty signals")
    }

    pub fn from_preset(_preset: &Preset) -> Self {
        todo!("presets: rows from the params (sorted by key, like to_rows), one LoraRow per change")
    }

    /// The preset the form says, or why it can't be kept: a name that isn't a valid
    /// `PresetName`, or what `Preset::validate` refuses. Rows with an empty key or file are left
    /// out, as the scene's editor does.
    pub fn to_preset(&self) -> Result<Preset, String> {
        todo!("presets: PresetName::try_from, to_params(rows, &Params::new()), Preset::validate")
    }
}

impl Doc {
    /// Puts `preset` on scenes `range` (`Storyline::apply`), then evaluates the scenes again:
    /// their params changed, so their evaluated prompt is stale, and a refinement of the old
    /// one is dropped by `evaluate`. All or nothing: on `Err` nothing changed, and the text
    /// is what to show (`paste_error`'s way).
    ///
    /// Applying does not save: the storyline shows as unsaved, like after any edit.
    #[allow(dead_code)] // skeleton: nothing calls it until `ApplyPreset` is written
    pub(super) fn apply_preset(
        &mut self,
        _preset: &Preset,
        _range: RangeSlice,
    ) -> Result<(), String> {
        todo!("presets: storyline.apply, map ApplyError to text, evaluate_all")
    }
}

impl Doc {
    /// Takes every LoRA off scenes `range` (`Storyline::clear_loras`), and gives how many scenes
    /// had some, for the note. `Err` is what to show: the range is not in the storyline.
    ///
    /// The prompts are not evaluated again: a LoRA is not part of the text. The storyline shows
    /// as unsaved; nothing is asked first, since nothing is saved until Save.
    #[allow(dead_code)] // skeleton: nothing calls it until `ClearLoras` is written
    pub(super) fn clear_loras(&mut self, _range: RangeSlice) -> Result<usize, String> {
        todo!("presets: storyline.clear_loras, map RangeError to text")
    }
}

/// The editor of the user's presets: a picker (`presets.names`) with "New", and under it the form
/// of the picked one: name, params, LoRA changes, Save, Delete.
///
/// The LoRA file of a change is picked from the user's own LoRAs (`user_models`, loader `Lora`),
/// of any family: a preset is not tied to a workflow, so none is known to filter by. A file that
/// is in a preset and not in the user's list any more is shown as it is, flagged.
#[component]
#[allow(dead_code)] // skeleton: not mounted yet
pub(super) fn PresetPanel(presets: Presets, user_models: UserModels) -> impl IntoView {
    let _ = (presets, user_models);
    todo!("presets: picker, form, save and delete buttons; unsaved-changes note");
    // the `()` types the body: without it the never type falls back to `()` by accident (denied)
    #[allow(unreachable_code)]
    ()
}

/// Picks a preset and a range of scenes, and puts the one on the other (`Doc::apply_preset`).
/// The range is the same slider `QueueRange` has, over the scenes of `doc`. An error from the
/// apply is shown under it and nothing changed; a success says how many scenes it went on.
///
/// Disabled while no preset is picked. An image-to-video storyline can take a preset that has
/// only params, or removals: one with an LoRA to add is refused by the apply, with the scene
/// that refused.
#[component]
#[allow(dead_code)] // skeleton: not mounted yet
pub(super) fn ApplyPreset(doc: RwSignal<Doc>, presets: Presets) -> impl IntoView {
    let _ = (doc, presets);
    todo!("presets: select over presets.names, RangeSlider, Apply button, note");
    // the `()` types the body: without it the never type falls back to `()` by accident (denied)
    #[allow(unreachable_code)]
    ()
}

/// "Clear LoRAs (#3–#7)": takes every LoRA off the scenes of the shared range (`Doc::clear_loras`),
/// and says how many scenes had some ("Cleared 3 scenes", or that there was nothing to clear).
/// The label carries the range, so what it will hit is on the button.
///
/// Not shown on an image-to-video storyline: its scenes have no LoRAs. It takes the range from
/// the one signal `QueueRange` and `ApplyPreset` use too (`planning/presets.md`, step 5).
#[component]
#[allow(dead_code)] // skeleton: not mounted yet
pub(super) fn ClearLoras(doc: RwSignal<Doc>, range: Signal<RangeSlice>) -> impl IntoView {
    let _ = (doc, range);
    todo!("presets: button over the range, note of how many scenes had LoRAs");
    // the `()` types the body: without it the never type falls back to `()` by accident (denied)
    #[allow(unreachable_code)]
    ()
}

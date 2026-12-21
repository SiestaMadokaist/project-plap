//! Presets on the storyboard page: making and keeping them, and putting one on a range of scenes.
//!
//! `StorylineView` mounts `<ApplyPreset>` and `<ClearLoras>` next to `<QueueRange>` (all three act
//! on the one range of `generate::shared_range`), and the page mounts `<PresetPanel>`.
//!
//! A preset is **copied** onto the scenes, not linked: editing or deleting it later changes no
//! story, and a story keeps working when the preset is gone.

use std::sync::atomic::{AtomicUsize, Ordering};

use domain::{
    storyboard::{
        inference::{LorasError, MAX_LORAS},
        preset::{LoraAction, LoraChange, Preset, PresetCategory, PresetId, PresetName},
        storyline::{ApplyError, StorylineType},
    },
    user::AllowedModel,
};
use leptos::prelude::*;
use pkg::{
    comfy::workflow::template::Loader,
    prompt::base::Params,
    types::{
        error::FormatError,
        range::{RangeError, RangeSlice},
    },
};
use wasm_bindgen_futures::spawn_local;

use super::{models::UserModels, Doc, ParamEditor, ParamRow};
use crate::api::preset::PresetApi;

/// The user's presets and the one being edited: signals, and the trips to the API. Like
/// `Library` is for stories. Made while the page is built.
#[derive(Clone, Copy)]
pub(super) struct Presets {
    api: StoredValue<PresetApi>,
    /// the ids on the server, sorted by category, then name (the server sorts)
    pub ids: RwSignal<Vec<PresetId>>,
    /// the category whose presets the pickers list, in the editor and in `ApplyPreset`
    pub category: RwSignal<Option<PresetCategory>>,
    /// the one picked, in the editor and in `ApplyPreset`. Always of `category`.
    pub selected: RwSignal<Option<PresetId>>,
    /// the picked one as the server has it, `None` until it has been read
    pub loaded: RwSignal<Option<Preset>>,
    /// the last list, read, save or delete error
    pub error: RwSignal<Option<String>>,
    /// the last save or delete that went through
    pub note: RwSignal<Option<String>>,
}

impl Presets {
    /// Must be called while the page is being built.
    pub fn new(api: PresetApi) -> Self {
        Self {
            api: StoredValue::new(api),
            ids: RwSignal::new(Vec::new()),
            category: RwSignal::new(None),
            selected: RwSignal::new(None),
            loaded: RwSignal::new(None),
            error: RwSignal::new(None),
            note: RwSignal::new(None),
        }
    }

    /// Every category that has a preset, sorted. A category exists while it has a preset.
    pub fn categories(&self) -> Vec<PresetCategory> {
        self.ids.with(|ids| categories(ids))
    }

    /// The names of the presets of the picked category, sorted.
    pub fn names(&self) -> Vec<PresetName> {
        let Some(category) = self.category.get() else {
            return Vec::new();
        };
        self.ids.with(|ids| {
            ids.iter()
                .filter(|id| id.category == category)
                .map(|id| id.name.clone())
                .collect()
        })
    }

    /// Lists the ids again. Run once when the page opens, and after a save or a delete.
    pub fn refresh(&self) {
        let this = *self;
        let api = self.api.get_value();
        spawn_local(async move {
            match api.list().await {
                Ok(ids) => {
                    // a category goes when its last preset does
                    let gone = this
                        .category
                        .try_get_untracked()
                        .flatten()
                        .is_some_and(|c| !ids.iter().any(|id| id.category == c));
                    if gone {
                        this.category.try_set(None);
                    }
                    this.ids.try_set(ids);
                }
                Err(e) => {
                    this.error
                        .try_set(Some(format!("Failed to list presets: {e}")));
                }
            }
        });
    }

    /// Picks the category whose presets are listed. The preset picked stays only if it is of that
    /// category; if it doesn't, nothing is picked, and this says so (`false`) so the caller can
    /// drop what it shows of it.
    pub fn open_category(&self, category: Option<PresetCategory>) -> bool {
        let stays = self
            .selected
            .get_untracked()
            .is_some_and(|id| Some(&id.category) == category.as_ref());
        self.category.set(category);
        if !stays {
            self.open(None);
        }
        stays
    }

    /// Picks `name` and reads it into `loaded`. A read that comes back after another pick is
    /// dropped, as `Library::open` does.
    pub fn open(&self, name: Option<PresetId>) {
        let this = *self;
        self.error.set(None);
        self.note.set(None);
        self.selected.set(name.clone());
        // not the previous one: `ApplyPreset` must never put a preset other than the picked one
        self.loaded.set(None);
        let Some(name) = name else { return };
        let api = self.api.get_value();
        spawn_local(async move {
            let reply = api.read(name.clone()).await;
            if this.selected.try_get_untracked().flatten().as_ref() != Some(&name) {
                return;
            }
            match reply {
                Ok(preset) => {
                    this.loaded.try_set(Some(preset));
                }
                Err(e) => {
                    this.error
                        .try_set(Some(format!("Failed to open {name}: {e}")));
                    // cleared so that picking it again retries
                    this.selected.try_set(None);
                }
            }
        });
    }

    /// Keeps `preset` (a new one, or a changed one), then refreshes the names. A renamed preset,
    /// or one moved to another category, is a save under the new id and a delete of the old:
    /// `old` is that one.
    pub fn save(&self, preset: Preset, old: Option<PresetId>) {
        let this = *self;
        let api = self.api.get_value();
        self.error.set(None);
        self.note.set(None);
        spawn_local(async move {
            let name = preset.id.clone();
            if let Err(e) = api.write(preset.clone()).await {
                this.error
                    .try_set(Some(format!("Failed to save {name}: {e}")));
                return;
            }
            // a crash between the two leaves both: harmless
            if let Some(old) = old.filter(|old| *old != name) {
                if let Err(e) = api.delete(old.clone()).await {
                    this.error.try_set(Some(format!(
                        "Saved {name}, but failed to remove the old {old}: {e}"
                    )));
                }
            }
            this.note.try_set(Some(format!("Saved {name}")));
            this.category.try_set(Some(name.category.clone()));
            this.selected.try_set(Some(name));
            this.loaded.try_set(Some(preset));
            this.refresh();
        });
    }

    pub fn delete(&self, name: PresetId) {
        let this = *self;
        let api = self.api.get_value();
        self.error.set(None);
        self.note.set(None);
        spawn_local(async move {
            if let Err(e) = api.delete(name.clone()).await {
                this.error
                    .try_set(Some(format!("Failed to delete {name}: {e}")));
                return;
            }
            if this.selected.try_get_untracked().flatten().as_ref() == Some(&name) {
                this.selected.try_set(None);
                this.loaded.try_set(None);
            }
            this.note.try_set(Some(format!("Deleted {name}")));
            this.refresh();
        });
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

impl LoraRow {
    fn new(file: String, action: LoraAction) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            file: RwSignal::new(file),
            action: RwSignal::new(action),
        }
    }
}

/// A preset while it is being edited: the name, the params as rows (they keep their order and
/// may be half typed, like the scene's), and the LoRA changes. `to_preset` is what is saved.
#[derive(Clone)]
pub(super) struct PresetForm {
    /// what it is filed under; typed, so a new category is made by typing it
    pub category: RwSignal<String>,
    pub name: RwSignal<String>,
    pub params: RwSignal<Vec<ParamRow>>,
    pub loras: RwSignal<Vec<LoraRow>>,
}

impl PresetForm {
    /// an empty form, for a new preset: filed under `category`, the one on show, to start with
    pub fn blank(category: Option<&PresetCategory>) -> Self {
        Self {
            category: RwSignal::new(category.map(|c| c.0.clone()).unwrap_or_default()),
            name: RwSignal::new(String::new()),
            params: RwSignal::new(Vec::new()),
            loras: RwSignal::new(Vec::new()),
        }
    }

    pub fn from_preset(preset: &Preset) -> Self {
        Self {
            category: RwSignal::new(preset.id.category.0.clone()),
            name: RwSignal::new(preset.id.name.0.clone()),
            params: RwSignal::new(super::to_rows(&preset.params)),
            loras: RwSignal::new(
                preset
                    .loras
                    .iter()
                    .map(|change| LoraRow::new(change.name.clone(), change.action))
                    .collect(),
            ),
        }
    }

    /// The id the form says, or why it can't be one: a category or a name that isn't valid.
    /// Both are trimmed.
    fn id(&self) -> Result<PresetId, String> {
        let why = |e: FormatError| match e {
            FormatError::InvalidContent(why) | FormatError::InvalidPrefix(why) => why,
        };
        let category = PresetCategory::try_from(self.category.get_untracked().trim().to_string())
            .map_err(why)?;
        let name =
            PresetName::try_from(self.name.get_untracked().trim().to_string()).map_err(why)?;
        Ok(PresetId { category, name })
    }

    /// The preset the form says, or why it can't be kept: an id that isn't valid, or what
    /// `Preset::validate` refuses. Rows with an empty key or file are left out, as the scene's
    /// editor does.
    pub fn to_preset(&self) -> Result<Preset, String> {
        let id = self.id()?;
        let params = self
            .params
            .with_untracked(|rows| super::to_params(rows, &Params::new()));
        let loras = self.loras.with_untracked(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let file = row.file.get_untracked().trim().to_string();
                    (!file.is_empty()).then(|| LoraChange {
                        name: file,
                        action: row.action.get_untracked(),
                    })
                })
                .collect()
        });
        let preset = Preset { id, params, loras };
        preset.validate().map_err(|e| e.to_string())?;
        Ok(preset)
    }
}

/// What a range error says, for the note under the buttons.
fn range_text(error: RangeError) -> String {
    match error {
        RangeError::Overflow(last, target) => format!(
            "Scene #{} doesn't exist: the storyline has {}",
            target.0, last.0
        ),
        RangeError::Underflow(first, target) => {
            format!("Scene #{} is before the first one (#{})", target.0, first.0)
        }
    }
}

impl Doc {
    /// Puts `preset` on scenes `range` (`Storyline::apply`), then evaluates the scenes again:
    /// their params changed, so their evaluated prompt is stale, and a refinement of the old
    /// one is dropped by `evaluate`. All or nothing: on `Err` nothing changed, and the text
    /// is what to show (`paste_error`'s way).
    ///
    /// Applying does not save: the storyline shows as unsaved, like after any edit.
    pub(super) fn apply_preset(
        &mut self,
        preset: &Preset,
        range: RangeSlice,
    ) -> Result<(), String> {
        self.storyline
            .apply(preset, range)
            .map_err(|e| match e {
                ApplyError::Range(e) => range_text(e),
                ApplyError::Loras { scene, why } => match why {
                    LorasError::Unsupported => format!(
                        "Scene #{} is a video and takes no LoRA: take the ones to add out of the preset",
                        scene.0
                    ),
                    LorasError::TooMany { would_have } => format!(
                        "Scene #{} would have {would_have} LoRAs, and a scene holds at most {MAX_LORAS}",
                        scene.0
                    ),
                },
            })?;
        self.presets_applied += 1;
        self.evaluate_all();
        Ok(())
    }

    /// Takes every LoRA off scenes `range` (`Storyline::clear_loras`), and gives how many scenes
    /// had some, for the note. `Err` is what to show: the range is not in the storyline.
    ///
    /// The prompts are not evaluated again: a LoRA is not part of the text. The storyline shows
    /// as unsaved; nothing is asked first, since nothing is saved until Save.
    pub(super) fn clear_loras(&mut self, range: RangeSlice) -> Result<usize, String> {
        self.storyline.clear_loras(range).map_err(range_text)
    }
}

/// The user's own LoRA files, of any family: a preset is not tied to a workflow, so none is
/// known to filter by. `None` until the models are loaded (or if they failed to).
fn lora_files(models: &Option<Result<Vec<AllowedModel>, String>>) -> Option<Vec<String>> {
    match models {
        Some(Ok(models)) => Some(
            models
                .iter()
                .filter(|m| m.loader == Loader::Lora)
                .map(|m| m.file.clone())
                .collect(),
        ),
        _ => None,
    }
}

fn action_value(action: LoraAction) -> &'static str {
    match action {
        LoraAction::Add => "add",
        LoraAction::Remove => "remove",
    }
}

/// The categories of `ids`, each once, sorted: what the pickers and the category field list.
fn categories(ids: &[PresetId]) -> Vec<PresetCategory> {
    let mut categories: Vec<PresetCategory> = ids.iter().map(|id| id.category.clone()).collect();
    categories.sort();
    categories.dedup();
    categories
}

/// The two pickers of a preset: its category first, then its name among the presets of that
/// category (disabled until a category is picked). `on_pick` is told what is picked after every
/// change, `None` when nothing is any more (the category changed to one the preset isn't in, or
/// the empty option was picked); the picker itself has already opened it.
#[component]
fn PresetPicker(
    presets: Presets,
    #[prop(into)] on_pick: Callback<Option<PresetId>>,
) -> impl IntoView {
    let on_category = move |ev: leptos::ev::Event| {
        let category = PresetCategory::try_from(event_target_value(&ev)).ok();
        if !presets.open_category(category) {
            on_pick.run(None);
        }
    };
    let on_name = move |ev: leptos::ev::Event| {
        let id = presets.category.get_untracked().and_then(|category| {
            let name = PresetName::try_from(event_target_value(&ev)).ok()?;
            Some(PresetId { category, name })
        });
        presets.open(id.clone());
        on_pick.run(id);
    };
    view! {
        <select class="panel-input tpl-select" on:change=on_category>
            <option value="" prop:selected=move || presets.category.get().is_none()>
                "— choose a category —"
            </option>
            <For
                each=move || presets.categories()
                key=|category| category.clone()
                children=move |category| {
                    let this = category.clone();
                    let label = category.0.clone();
                    view! {
                        <option
                            value=category.0
                            prop:selected=move || presets.category.get().as_ref() == Some(&this)
                        >
                            {label}
                        </option>
                    }
                }
            />
        </select>
        <select
            class="panel-input tpl-select"
            disabled=move || presets.category.get().is_none()
            on:change=on_name
        >
            <option value="" prop:selected=move || presets.selected.get().is_none()>
                "— choose a preset —"
            </option>
            <For
                each=move || presets.names()
                key=|name| name.clone()
                children=move |name| {
                    let this = name.clone();
                    let label = name.0.clone();
                    view! {
                        <option
                            value=name.0
                            prop:selected=move || {
                                presets.selected.get().is_some_and(|id| id.name == this)
                            }
                        >
                            {label}
                        </option>
                    }
                }
            />
        </select>
    }
}

/// The editor of the user's presets: a category and a name picker with "New", and under it the form
/// of the picked one: category, name, params, LoRA changes, Save, Delete.
///
/// The LoRA file of a change is typed or picked from the user's own LoRAs (`user_models`, loader
/// `Lora`), of any family. A file that is in a preset and not in the user's list any more is shown
/// as it is, flagged.
#[component]
pub(super) fn PresetPanel(presets: Presets, user_models: UserModels) -> impl IntoView {
    // `None` until a preset is picked or "New" is pressed
    let form = RwSignal::new(None::<PresetForm>);
    // the name the form was read under, which a rename has to remove
    let old = RwSignal::new(None::<PresetId>);
    Effect::new(move |_| {
        if let Some(preset) = presets.loaded.get() {
            old.set(Some(preset.id.clone()));
            form.set(Some(PresetForm::from_preset(&preset)));
        }
    });

    let files = Memo::new(move |_| user_models.with(lora_files));

    let on_pick = Callback::new(move |id: Option<PresetId>| {
        if id.is_none() {
            form.set(None);
            old.set(None);
        }
    });
    let on_new = move |_| {
        presets.selected.set(None);
        presets.loaded.set(None);
        presets.error.set(None);
        presets.note.set(None);
        old.set(None);
        form.set(Some(PresetForm::blank(
            presets.category.get_untracked().as_ref(),
        )));
    };

    view! {
        <div class="preset-panel">
            <p class="muted">
                "Saved sets of params and LoRA changes. Put one on scenes from the Scenes tab."
            </p>
            <div class="preset-body">
                {move || presets.error.get().map(|e| view! { <p class="auth-error">{e}</p> })}
                {move || presets.note.get().map(|n| view! { <p class="muted">{n}</p> })}
                <div class="tpl-picker">
                    <PresetPicker presets on_pick />
                    <button class="ghost-btn" on:click=on_new>
                        "+ New"
                    </button>
                </div>
                {move || {
                    (presets.selected.get().is_some() && form.with(Option::is_none))
                        .then(|| view! { <p class="muted">"Loading…"</p> })
                }}
                <datalist id="preset-categories">
                    <For
                        each=move || presets.categories()
                        key=|category| category.clone()
                        children=move |category| view! { <option value=category.0></option> }
                    />
                </datalist>
                <datalist id="preset-loras">
                    <For
                        each=move || files.get().unwrap_or_default()
                        key=|file| file.clone()
                        children=move |file| view! { <option value=file></option> }
                    />
                </datalist>
                {move || form.get().map(|f| view! { <PresetEditor form=f old presets files /> })}
            </div>
        </div>
    }
}

/// The form of one preset, with its Save and Delete.
#[component]
fn PresetEditor(
    form: PresetForm,
    old: RwSignal<Option<PresetId>>,
    presets: Presets,
    files: Memo<Option<Vec<String>>>,
) -> impl IntoView {
    let PresetForm {
        category,
        name,
        params,
        loras,
    } = form.clone();

    let on_add_lora = move |_| {
        loras.update(|l| l.push(LoraRow::new(String::new(), LoraAction::Add)));
    };
    let on_save = {
        let form = form.clone();
        move |_| match form.to_preset() {
            Ok(preset) => presets.save(preset, old.get_untracked()),
            Err(why) => presets.error.set(Some(why)),
        }
    };
    let on_delete = move |_| {
        let Some(name) = old.get_untracked() else {
            return;
        };
        if window()
            .confirm_with_message(&format!(
                "Delete preset {name}? Scenes it was put on keep what they got."
            ))
            .unwrap_or(false)
        {
            presets.delete(name);
        }
    };

    view! {
        <div class="preset-form">
            <label class="field-label">"Category"</label>
            <input
                class="panel-input"
                list="preset-categories"
                placeholder="characters, background… (a new one is made by typing it)"
                prop:value=move || category.get()
                on:input=move |ev| category.set(event_target_value(&ev))
            />
            <label class="field-label">"Name"</label>
            <input
                class="panel-input"
                placeholder="lowercase letters, digits, _ and -"
                prop:value=move || name.get()
                on:input=move |ev| name.set(event_target_value(&ev))
            />
            <ParamEditor
                label="Params (put on each scene; the scene's other params stay)"
                rows=params
                on_change=Callback::new(|_| ())
            />
            <div class="scene-column">
                <label class="field-label">"LoRA changes"</label>
                <For
                    each=move || loras.get()
                    key=|row| row.id
                    children=move |row| {
                        let unknown = move || {
                            let file = row.file.get();
                            let file = file.trim();
                            !file.is_empty()
                                && files
                                    .get()
                                    .is_some_and(|known| !known.iter().any(|k| k == file))
                        };
                        view! {
                            <div class="preset-lora-row">
                                <select
                                    class="panel-input"
                                    on:change=move |ev| {
                                        row.action
                                            .set(
                                                if event_target_value(&ev) == "remove" {
                                                    LoraAction::Remove
                                                } else {
                                                    LoraAction::Add
                                                },
                                            )
                                    }
                                >
                                    {[LoraAction::Add, LoraAction::Remove]
                                        .into_iter()
                                        .map(|a| {
                                            view! {
                                                <option
                                                    value=action_value(a)
                                                    prop:selected=move || row.action.get() == a
                                                >
                                                    {action_value(a)}
                                                </option>
                                            }
                                        })
                                        .collect_view()}
                                </select>
                                <input
                                    class="panel-input"
                                    class:needs-value=unknown
                                    list="preset-loras"
                                    placeholder="LoRA file"
                                    title=move || {
                                        unknown().then_some("Not one of your LoRAs any more")
                                    }
                                    prop:value=move || row.file.get()
                                    on:input=move |ev| row.file.set(event_target_value(&ev))
                                />
                                <button
                                    class="peek-btn danger"
                                    title="Remove change"
                                    on:click=move |_| loras.update(|l| l.retain(|x| x.id != row.id))
                                >
                                    "✕"
                                </button>
                            </div>
                        }
                    }
                />
                <button class="ghost-btn" on:click=on_add_lora>
                    "+ Add LoRA change"
                </button>
            </div>
            <div class="preset-actions">
                <button class="ghost-btn" on:click=on_save>
                    "Save preset"
                </button>
                <button
                    class="ghost-btn danger"
                    disabled=move || old.get().is_none()
                    on:click=on_delete
                >
                    "Delete"
                </button>
            </div>
        </div>
    }
}

/// Picks a preset, and puts it on the scenes of the shared range (`Doc::apply_preset`). An error
/// from the apply is shown under it and nothing changed; a success says how many scenes it went
/// on. It puts the preset as the server has it, not the form's unsaved edits.
///
/// Disabled until the picked preset is read. An image-to-video storyline can take a preset that
/// has only params, or removals: one with an LoRA to add is refused by the apply, with the scene
/// that refused.
#[component]
pub(super) fn ApplyPreset(
    doc: RwSignal<Doc>,
    presets: Presets,
    range: Signal<RangeSlice>,
) -> impl IntoView {
    let note = RwSignal::new(None::<Result<String, String>>);
    let ready = move || presets.loaded.with(Option::is_some);
    let tipe = doc.with_untracked(|d| d.storyline.tipe);

    let on_apply = move |_| {
        let Some(preset) = presets.loaded.get_untracked() else {
            return;
        };
        let range = range.get_untracked();
        let size = range.to().0 - range.from().0 + 1;
        let applied = doc.try_update(|d| d.apply_preset(&preset, range));
        note.set(applied.map(|applied| {
            applied.map(|()| {
                let scenes = if size == 1 { "scene" } else { "scenes" };
                format!("Put {} on {size} {scenes}", preset.id)
            })
        }));
    };
    let on_clear = move |_| {
        let range = range.get_untracked();
        let cleared = doc.try_update(|d| d.clear_loras(range));
        note.set(cleared.map(|cleared| {
            cleared.map(|n| match n {
                0 => "None of those scenes had a LoRA".to_string(),
                1 => "Cleared the LoRAs of 1 scene".to_string(),
                n => format!("Cleared the LoRAs of {n} scenes"),
            })
        }));
    };
    let label = move || {
        let r = range.get();
        if r.from() == r.to() {
            format!("#{}", r.from().0)
        } else {
            format!("#{}–#{}", r.from().0, r.to().0)
        }
    };

    view! {
        <div class="preset-apply">
            <PresetPicker presets on_pick=Callback::new(|_| ()) />
            <button
                class="ghost-btn"
                disabled=move || !ready()
                title="Copy the preset onto these scenes. Nothing is saved until Save."
                on:click=on_apply
            >
                {move || format!("Apply to {}", label())}
            </button>
            <Show when=move || tipe == StorylineType::T2I>
                <button
                    class="ghost-btn"
                    title="Take every LoRA off these scenes. Nothing is saved until Save."
                    on:click=on_clear
                >
                    {move || format!("Clear LoRAs ({})", label())}
                </button>
            </Show>
        </div>
        {move || {
            note.get()
                .map(|outcome| match outcome {
                    Ok(text) => view! { <p class="muted">{text}</p> }.into_any(),
                    Err(text) => view! { <p class="auth-error">{text}</p> }.into_any(),
                })
        }}
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::preset::{PresetCategory, PresetId, PresetName};

    use super::categories;

    fn id(category: &str, name: &str) -> PresetId {
        PresetId {
            category: PresetCategory(category.into()),
            name: PresetName(name.into()),
        }
    }

    #[test]
    fn a_category_is_listed_once_and_sorted() {
        let ids = [id("a", "x"), id("a", "y"), id("b", "x"), id("c", "z")];
        assert_eq!(
            categories(&ids),
            ["a", "b", "c"].map(|c| PresetCategory(c.into()))
        );
        assert!(categories(&[]).is_empty());
    }
}

//! MVP storyline editor. Edits live in memory until the storyline is saved
//! through the template API.

mod args;
mod draft_id;
mod generate;
mod image;
mod library;
mod loras;
mod models;
mod presets;
mod preview;
mod scene_list;
mod story_dialog;
mod workflow;

use std::{
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use domain::{
    errors::DomainError,
    storage::StorageBucket,
    storyboard::draft::DraftID,
    storyboard::{
        draft::Draft,
        inference::{InferenceArgs, Medium, I2V, T2I},
        storyline::{Storyline, StorylineId, StorylineType},
        workflow::Theme,
    },
};
use leptos::prelude::*;
use pkg::comfy::workflow::template::WorkflowMeta;
use pkg::types::range::RangeSlice;
use pkg::{
    auth::claims::Username,
    auth::claims::JWT,
    prompt::{
        base::{Compiled, Params, VarName, VarValue},
        error::PromptError,
        raw::Raw,
        template::Template,
    },
    types::{
        strings::URL,
        time::Second,
        unit::{Counter, Px},
    },
};
use serde_json::Value;
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlElement;

use self::{
    args::ArgsInput,
    draft_id::{fill_ids, mint},
    generate::{generate_scene, shared_range, GenerateButton, Generation, QueueRange, Senders},
    image::SceneImages,
    image::{Frame, ImageState},
    library::Library,
    models::{load_user_models, UserModels},
    presets::{ApplyPreset, PresetPanel, Presets},
    preview::DraftPreview,
    scene_list::{is_marked, neighbour, open_scene, SceneList},
    story_dialog::StoryDialog,
    workflow::WorkflowPicker,
};
use crate::{
    api::{
        plap::PlapApi, preset::PresetApi, template::TemplateApi, upload::UploadApi,
        worker::WorkerApi,
    },
    api_host::{use_host, ApiHost, Work},
    cancel::Cancel,
    clipboard,
    components::{dash_bar::DashBar, live_preview::LivePreview, page_title::use_page_title},
    debounce::debounced,
    env::ENV,
    session,
};

/// How long typing has to pause before a scene is re-evaluated.
const EDIT_DEBOUNCE: Duration = Duration::from_secs(1);
/// How long the "copied" note stays up.
const COPIED_NOTE: Duration = Duration::from_secs(2);

/// The short name of a storyline type, as shown on the page and in the tab.
fn tipe_label(tipe: StorylineType) -> &'static str {
    match tipe {
        StorylineType::T2I => "T2I",
        StorylineType::I2V => "I2V",
    }
}

/// The value of a `data-tipe` attribute, which the styles colour by.
fn tipe_attr(tipe: Option<StorylineType>) -> Option<&'static str> {
    tipe.map(|tipe| match tipe {
        StorylineType::T2I => "t2i",
        StorylineType::I2V => "i2v",
    })
}

/// An empty scene with the default args for `tipe`.
/// The steps the workflow `name` is meant to run with, going by its name.
fn workflow_steps(name: &str) -> Option<i32> {
    match name {
        _ if !name.starts_with("anima") => None,
        _ if name.split(['-', '_']).any(|part| part == "sgm") => Some(30),
        _ => Some(8),
    }
}

fn blank_draft(tipe: StorylineType) -> Draft {
    let args = match tipe {
        StorylineType::T2I => InferenceArgs::Anima(T2I {
            width: Px(800),
            height: Px(1008),
            n: Counter(1),
            step: Counter(8),
            loras: Vec::new(),
        }),
        StorylineType::I2V => InferenceArgs::LTX(I2V {
            duration: Second(10),
            fps: Counter(20),
            image_ref: None,
            last_image_ref: None,
            megapixels: None,
        }),
    };
    // the `Doc` it goes into gives it its id
    Draft {
        id: None,
        preview: None,
        raw: Raw::new(Template(String::new()), Template("".into())),
        evaluated: None,
        args,
    }
}

/// A copy of `draft` to go after it. A video that ends on an image is followed by
/// one that starts from it, and has no last image yet.
fn follow_up(draft: &Draft) -> Draft {
    let mut next = draft.clone();
    // it is another draft, which nothing has been generated from
    next.id = None;
    next.preview = None;
    if let InferenceArgs::LTX(i2v) = &mut next.args {
        if let Some(last) = i2v.last_image_ref.take() {
            i2v.image_ref = Some(last);
        }
    }
    next
}

/// A storyline plus a stable key for each scene. `Draft` has no id, and
/// positions change when scenes are deleted or reordered.
struct Doc {
    storyline: Storyline,
    /// `keys[i]` identifies `storyline.scenes[i]`
    keys: Vec<usize>,
    next_key: usize,
    /// last evaluation or refine error, by scene key
    errors: HashMap<usize, String>,
    /// the storyline as the server has it, `None` if it was never saved
    saved: Option<Value>,
    saving: bool,
    deleting: bool,
    /// last save or delete error
    sync_error: Option<String>,
    /// why the last paste of a scene didn't go through
    paste_error: Option<String>,
    /// keys of the scenes waiting on the refiner
    refining: HashMap<usize, Cancel>,
    /// `(done, total)` while every scene is being refined
    refine_progress: Option<(usize, usize)>,
    /// this session's image uploads, by scene key and frame
    images: HashMap<(usize, Frame), ImageState>,
    /// the last request to generate each scene, by scene key
    generations: HashMap<usize, Generation>,
    /// what the picked workflow takes, `None` until it is known
    meta: Option<WorkflowMeta>,
    /// who new drafts are made by
    author: Username,
    /// how many times a preset was put on scenes. It writes their params past the scene
    /// editors, which then have to read them again
    presets_applied: u32,
}

impl Doc {
    fn new(mut storyline: Storyline, saved: Option<Value>, author: Username) -> Self {
        // an older storyline then shows as unsaved, since its ids are new
        fill_ids(&mut storyline.scenes, &author);
        let count = storyline.scenes.len();
        Self {
            storyline,
            keys: (0..count).collect(),
            next_key: count,
            errors: HashMap::new(),
            saved,
            saving: false,
            deleting: false,
            sync_error: None,
            paste_error: None,
            refining: HashMap::new(),
            refine_progress: None,
            images: HashMap::new(),
            generations: HashMap::new(),
            meta: None,
            author,
            presets_applied: 0,
        }
    }

    /// Compared as JSON values, which ignore the order of params.
    fn is_unsaved(&self) -> bool {
        self.saved.is_none() || serde_json::to_value(&self.storyline).ok() != self.saved
    }

    /// Scene `key` as text for the clipboard. It has no id: whoever pastes it makes one.
    fn copy_text(&self, key: usize) -> Option<String> {
        let mut draft = self.scene(key)?.clone();
        draft.id = None;
        serde_json::to_string(&draft).ok()
    }

    /// Adds the scene in `text` after scene `after`, or at the end. It brings its
    /// preview along, under an id of its own.
    fn paste(&mut self, after: Option<usize>, text: &str) -> Result<(), String> {
        let draft: Draft = serde_json::from_str(text)
            .map_err(|_| "The clipboard doesn't hold a copied scene".to_string())?;
        let same_kind = std::mem::discriminant(&draft.args)
            == std::mem::discriminant(&blank_draft(self.storyline.tipe).args);
        if !same_kind {
            return Err(format!(
                "That scene is not {}, like this storyline",
                tipe_label(self.storyline.tipe)
            ));
        }
        match after.filter(|key| self.position(*key).is_some()) {
            Some(key) => self.insert_after(key, draft),
            None => self.push(draft),
        }
        Ok(())
    }

    /// Whether the draft `id` is here, without `url` as its preview yet.
    fn wants_preview(&self, id: &DraftID, url: &str) -> bool {
        self.storyline.scenes.iter().any(|draft| {
            draft.id.as_ref() == Some(id) && draft.preview.as_ref().is_none_or(|p| p.0 != url)
        })
    }

    fn set_preview(&mut self, id: &DraftID, url: String) {
        for draft in &mut self.storyline.scenes {
            if draft.id.as_ref() == Some(id) {
                draft.preview = Some(URL(url.clone()));
            }
        }
    }

    fn position(&self, key: usize) -> Option<usize> {
        self.keys.iter().position(|k| *k == key)
    }

    /// `None` once the scene has been deleted.
    fn scene(&self, key: usize) -> Option<&Draft> {
        self.storyline.scenes.get(self.position(key)?)
    }

    /// Whether there are t2i scenes, and every one has `steps`.
    fn all_have_steps(&self, steps: i32) -> bool {
        let mut t2i = self.storyline.scenes.iter().filter_map(|d| match &d.args {
            InferenceArgs::Anima(t2i) => Some(t2i.step.0),
            _ => None,
        });
        t2i.next()
            .is_some_and(|first| first == steps && t2i.all(|step| step == steps))
    }

    /// Gives every t2i scene `steps`.
    fn set_all_steps(&mut self, steps: i32) {
        for draft in &mut self.storyline.scenes {
            if let InferenceArgs::Anima(t2i) = &mut draft.args {
                t2i.step = Counter(steps);
            }
        }
    }

    fn scene_mut(&mut self, key: usize) -> Option<&mut Draft> {
        let position = self.position(key)?;
        self.storyline.scenes.get_mut(position)
    }

    fn push(&mut self, mut draft: Draft) {
        draft.id = Some(mint(&self.author));
        self.storyline.scenes.push(draft);
        self.keys.push(self.next_key);
        self.next_key += 1;
    }

    /// Adds `draft` before every other scene, which moves them all down by one.
    fn insert_first(&mut self, mut draft: Draft) {
        draft.id = Some(mint(&self.author));
        self.storyline.scenes.insert(0, draft);
        self.keys.insert(0, self.next_key);
        self.next_key += 1;
    }

    /// Adds `draft` right after scene `key`, which moves the scenes below it down
    /// by one. Goes last if `key` is gone.
    fn insert_after(&mut self, key: usize, mut draft: Draft) {
        draft.id = Some(mint(&self.author));
        let at = self.position(key).map_or(self.keys.len(), |i| i + 1);
        self.storyline.scenes.insert(at, draft);
        self.keys.insert(at, self.next_key);
        self.next_key += 1;
    }

    fn remove(&mut self, key: usize) {
        if let Some(position) = self.position(key) {
            self.storyline.scenes.remove(position);
            self.keys.remove(position);
            self.errors.remove(&key);
            self.generations.remove(&key);
            self.forget_images(key);
            self.cancel_refine(key);
        }
    }

    /// Evaluates scene `key`. An unchanged prompt keeps its refinement, a changed
    /// one drops it. On failure the previous result stays and the error is kept.
    fn evaluate(&mut self, key: usize) {
        let Some(position) = self.position(key) else {
            return;
        };
        let defaults = self.storyline.params.clone();
        let Some(draft) = self.storyline.scenes.get_mut(position) else {
            return;
        };
        match draft.raw.evaluated(defaults) {
            Ok(new) => {
                let unchanged = draft
                    .evaluated
                    .as_ref()
                    .is_some_and(|old| old.original == new.original);
                if !unchanged {
                    draft.evaluated = Some(new);
                    // what is being refined is not what is there any more
                    self.cancel_refine(key);
                }
                self.errors.remove(&key);
            }
            Err(e) => {
                self.errors.insert(key, describe(e));
            }
        }
    }

    fn evaluate_all(&mut self) {
        for key in self.keys.clone() {
            self.evaluate(key);
        }
    }

    /// Drops every scene, which turns pending work on them into a no-op.
    fn clear(&mut self) {
        for key in self.keys.clone() {
            self.forget_images(key);
            self.cancel_refine(key);
        }
        self.storyline.scenes.clear();
        self.keys.clear();
        self.errors.clear();
        self.generations.clear();
    }

    /// Marks scene `key` as refining and returns the prompt to send. `None` if
    /// there is nothing to send or it's already being refined.
    fn start_refine(&mut self, key: usize) -> Option<(Compiled, Medium, Cancel)> {
        let draft = self.scene(key)?;
        let medium = draft.args.medium();
        let original = draft.evaluated.as_ref()?.original.clone();
        if original.0.trim().is_empty() || self.refining.contains_key(&key) {
            return None;
        }
        let cancel = Cancel::new();
        self.refining.insert(key, cancel.clone());
        self.errors.remove(&key);
        Some((original, medium, cancel))
    }

    /// Calls off the refinement of scene `key`, if one is running. Its reply is
    /// ignored, whatever it turns out to be.
    fn cancel_refine(&mut self, key: usize) {
        if let Some(cancel) = self.refining.remove(&key) {
            cancel.abort();
        }
    }

    /// Records the reply to the refinement `token` started, unless that was
    /// called off, or a newer one took its place.
    fn finish_refine(
        &mut self,
        key: usize,
        token: u64,
        original: &Compiled,
        reply: Result<Compiled, DomainError>,
    ) {
        if self.refining.get(&key).map(Cancel::id) != Some(token) {
            return;
        }
        self.refining.remove(&key);
        match reply {
            Ok(prompt) => {
                let current = self
                    .scene_mut(key)
                    .and_then(|draft| draft.evaluated.as_mut())
                    // dropped if the prompt changed meanwhile
                    .filter(|e| e.original == *original);
                if let Some(e) = current {
                    *e = e.refined(prompt);
                }
            }
            Err(e) => {
                if self.scene(key).is_some() {
                    self.errors.insert(key, format!("Failed to refine: {e}"));
                }
            }
        }
    }

    /// Re-evaluates every scene and returns the ones that can be refined. `None`
    /// if a run is already going.
    fn start_refine_all(&mut self) -> Option<Vec<usize>> {
        if self.refine_progress.is_some() {
            return None;
        }
        self.evaluate_all();
        let keys: Vec<usize> = self
            .keys
            .iter()
            .copied()
            .filter(|key| !self.errors.contains_key(key))
            .collect();
        self.refine_progress = Some((0, keys.len()));
        Some(keys)
    }

    /// Moves scene `key` to where scene `target` currently is.
    fn move_to(&mut self, key: usize, target: usize) {
        if let (Some(from), Some(to)) = (self.position(key), self.position(target)) {
            let draft = self.storyline.scenes.remove(from);
            self.storyline.scenes.insert(to, draft);
            self.keys.remove(from);
            self.keys.insert(to, key);
        }
    }
}

/// Sends scene `key`'s evaluated prompt to the refiner and stores the reply as
/// `refined`. Safe to outlive the page.
async fn refine_scene(doc: RwSignal<Doc>, api: WorkerApi, key: usize) {
    let Some((original, medium, cancel)) = doc.try_update(|d| d.start_refine(key)).flatten() else {
        return;
    };
    let reply = api
        .refine(original.clone(), medium, &cancel)
        .await
        .map(|r| r.prompt);
    doc.try_update(|d| d.finish_refine(key, cancel.id(), &original, reply));
}

/// Re-evaluates every scene, then refines them one at a time.
async fn refine_all(doc: RwSignal<Doc>, api: WorkerApi) {
    let Some(keys) = doc.try_update(Doc::start_refine_all).flatten() else {
        return;
    };
    let total = keys.len();
    for (done, key) in keys.into_iter().enumerate() {
        let progress = doc.try_update(|d| {
            d.refine_progress = Some((done, total));
            // an edit since the start may have broken it, leaving an old prompt
            !d.errors.contains_key(&key)
        });
        match progress {
            Some(true) => refine_scene(doc, api.clone(), key).await,
            Some(false) => {}
            None => return,
        }
    }
    doc.try_update(|d| d.refine_progress = None);
}

fn describe(error: PromptError) -> String {
    match error {
        PromptError::MissingVariable(name) => format!("Missing a value for `{}`", name.0),
        PromptError::InvalidVariable(message) => format!("Invalid variable: {message}"),
    }
}

/// One editable param. Kept apart from the `HashMap` so rows keep their order,
/// and a key can be empty or duplicated while it's being typed.
#[derive(Clone, Copy)]
struct ParamRow {
    /// unique across every editor, so a new row never reuses a removed one's view
    id: usize,
    key: RwSignal<String>,
    value: RwSignal<String>,
}

impl ParamRow {
    fn new(key: String, value: String) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            key: RwSignal::new(key),
            value: RwSignal::new(value),
        }
    }
}

/// Sorted by key because `HashMap` has no stable order.
fn to_rows(params: &Params) -> Vec<ParamRow> {
    let mut pairs: Vec<(&VarName, &VarValue)> = params.iter().collect();
    pairs.sort_by(|a, b| a.0 .0.cmp(&b.0 .0));
    pairs
        .into_iter()
        .map(|(k, v)| ParamRow::new(k.0.clone(), v.0.clone()))
        .collect()
}

/// Rows with an empty key are skipped; for duplicate keys the last row wins. An
/// unset row is skipped too when `inherited` has the value, since the param then
/// comes from there anyway.
fn to_params(rows: &[ParamRow], inherited: &Params) -> Params {
    rows.iter()
        .filter_map(|row| {
            let key = VarName(row.key.get_untracked().trim().to_string());
            let value = VarValue(row.value.get_untracked());
            let from_above = value.is_unset() && inherited.get(&key).is_some_and(|v| !v.is_unset());
            (!key.0.is_empty() && !from_above).then_some((key, value))
        })
        .collect()
}

/// Matches the rows to the variables `used` by a template: drops unset rows that
/// are no longer used, and appends an unset row for each used variable that has
/// no row, which takes its value from `defaults`, if they have one.
fn sync_rows(rows: &mut Vec<ParamRow>, used: &[VarName]) {
    rows.retain(|row| {
        let key = row.key.get_untracked();
        let key = key.trim();
        key.is_empty()
            || row.value.get_untracked() != VarValue::UNSET
            || used.iter().any(|name| name.0 == key)
    });
    for name in used {
        let has_row = rows.iter().any(|r| r.key.get_untracked().trim() == name.0);
        if !has_row {
            rows.push(ParamRow::new(name.0.clone(), VarValue::unset().0));
        }
    }
}

/// Key/value editor over `rows`, which the caller owns. Every edit made here
/// reports the whole map through `on_change`. A row left unset takes the value
/// of the same key in `inherit`, which it shows dimmed as its placeholder.
#[component]
fn ParamEditor(
    label: &'static str,
    rows: RwSignal<Vec<ParamRow>>,
    on_change: Callback<Params>,
    #[prop(optional, into)] inherit: Option<Signal<Params>>,
) -> impl IntoView {
    let inherited = move || inherit.map(|p| p.get_untracked()).unwrap_or_default();
    let sync = move || on_change.run(rows.with_untracked(|r| to_params(r, &inherited())));

    let on_add = move |_| rows.update(|r| r.push(ParamRow::new(String::new(), String::new())));

    view! {
        <div class="scene-column">
            <label class="field-label">{label}</label>
            <For
                each=move || rows.get()
                key=|row| row.id
                children=move |row| {
                    let unset = move || row.value.with(|v| v == VarValue::UNSET);
                    // the value this row takes from above, if it has one
                    let from_above = move || {
                        let key = VarName(row.key.get().trim().to_string());
                        inherit
                            .and_then(|p| p.with(|p| p.get(&key).cloned()))
                            .filter(|v| !v.is_unset())
                            .map(|v| v.0)
                    };
                    let inheriting = move || unset() && from_above().is_some();
                    view! {
                        <div class="param-row">
                            <input
                                class="panel-input"
                                placeholder="key"
                                prop:value=move || row.key.get()
                                on:input=move |ev| {
                                    row.key.set(event_target_value(&ev));
                                    sync();
                                }
                            />
                            <input
                                class="panel-input"
                                class:inherited=inheriting
                                class:needs-value=move || unset() && from_above().is_none()
                                placeholder=move || {
                                    if !unset() {
                                        "value".to_string()
                                    } else {
                                        from_above().unwrap_or_else(|| "needs a value".to_string())
                                    }
                                }
                                title=move || {
                                    inheriting().then_some("Taken from the storyline's params")
                                }
                                prop:value=move || {
                                    if unset() { String::new() } else { row.value.get() }
                                }
                                on:input=move |ev| {
                                    row.value.set(event_target_value(&ev));
                                    sync();
                                }
                            />
                            <button
                                class="peek-btn danger"
                                title=move || {
                                    if from_above().is_some() {
                                        "Take the storyline's value again"
                                    } else {
                                        "Remove param"
                                    }
                                }
                                disabled=inheriting
                                on:click=move |_| {
                                    if from_above().is_some() {
                                        row.value.set(VarValue::unset().0);
                                    } else {
                                        rows.update(|r| r.retain(|x| x.id != row.id));
                                    }
                                    sync();
                                }
                            >
                                {move || if from_above().is_some() { "↺" } else { "✕" }}
                            </button>
                        </div>
                    }
                }
            />
            <button class="ghost-btn" on:click=on_add>
                "+ Add param"
            </button>
        </div>
    }
}

/// Storyline-wide settings: the workflow, picked from the ones the server has for
/// the storyline's type, on the left; the params shared by every scene on the right.
#[component]
fn StorylineSettings(
    doc: RwSignal<Doc>,
    api: StoredValue<WorkerApi>,
    plap: StoredValue<PlapApi>,
    user_models: UserModels,
) -> impl IntoView {
    let progress = Memo::new(move |_| doc.with(|d| d.refine_progress));
    let rows = RwSignal::new(doc.with_untracked(|d| to_rows(&d.storyline.params)));
    let on_change = Callback::new(move |params| doc.update(|d| d.storyline.params = params));

    view! {
        <div class="setup-columns">
            <div class="card scene-column">
                <h3 class="tpl-subtitle">"Workflow and models"</h3>
                <WorkflowPicker doc plap user_models />
            </div>

            <div class="card scene-column">
                <h3 class="tpl-subtitle">"Shared by every scene"</h3>
                <ParamEditor label="Storyline params" rows on_change />
                <div class="button-row">
                    <button class="ghost-btn" on:click=move |_| doc.update(Doc::evaluate_all)>
                        "Re-evaluate all scenes"
                    </button>
                    <button
                        class="ghost-btn"
                        disabled=move || progress.get().is_some()
                        on:click=move |_| spawn_local(refine_all(doc, api.get_value()))
                    >
                        {move || match progress.get() {
                            Some((done, total)) => {
                                format!("Refining {}/{total}…", total.min(done + 1))
                            }
                            None => "Re-refine all scenes".to_string(),
                        }}
                    </button>
                </div>
            </div>
        </div>
    }
}

/// One `Draft`: raw template, evaluated prompt and its refinement on the left,
/// the scene's params on the right. Edits to the template or the params
/// re-evaluate the scene after [`EDIT_DEBOUNCE`].
///
/// `scene` is a [`Doc`] key. `dragging` holds the key of the scene being dragged.
#[component]
fn SceneRow(
    doc: RwSignal<Doc>,
    scene: usize,
    dragging: RwSignal<Option<usize>>,
    api: StoredValue<WorkerApi>,
    uploads: StoredValue<UploadApi>,
    senders: StoredValue<Senders>,
    user_models: UserModels,
    /// the scene picked to be open
    picked: RwSignal<Option<usize>>,
    /// the scene that is open: the others are hidden, unless all are shown as a grid
    open: Memo<Option<usize>>,
    /// leaves the grid for this scene
    on_edit: Callback<usize>,
    /// pastes the clipboard's scene after the one given
    on_paste: Callback<usize>,
    /// the scenes Queue, Apply preset and Clear LoRAs act on
    range: Signal<RangeSlice>,
) -> impl IntoView {
    // only image-to-video scenes have images
    let has_image = doc.with_untracked(|d| {
        d.scene(scene)
            .is_some_and(|draft| matches!(draft.args, InferenceArgs::LTX(_)))
    });
    let refining = Memo::new(move |_| doc.with(|d| d.refining.contains_key(&scene)));
    // a row for every variable the template uses, so the ones taking the
    // storyline's value show it. Only the editor changes: nothing is stored until an edit.
    let stored_rows = move || {
        doc.with_untracked(|d| {
            let Some(draft) = d.scene(scene) else {
                return Vec::new();
            };
            let mut rows = to_rows(&draft.raw.params);
            if let Ok(used) = draft.raw.varnames() {
                sync_rows(&mut rows, &used);
            }
            rows
        })
    };
    // the editor's own copy of the params, which every edit writes back
    let rows = RwSignal::new(stored_rows());
    // so it is read again when a preset writes them, or the next edit (or Generate)
    // would put the old ones back
    let applied = Memo::new(move |_| doc.with(|d| d.presets_applied));
    let applied_before = applied.get_untracked();
    Effect::new(move |seen: Option<u32>| {
        let now = applied.get();
        if now != seen.unwrap_or(applied_before) {
            rows.set(stored_rows());
        }
        now
    });
    let inherited = Memo::new(move |_| doc.with(|d| d.storyline.params.clone()));

    let number = move || doc.with(|d| d.position(scene).map(|i| i + 1));
    // marked only when the range is some of the scenes, or every row would be
    let in_range = move || {
        let count = doc.with(|d| d.keys.len());
        number().is_some_and(|n| is_marked(range.get(), n, count))
    };
    let error = move || doc.with(|d| d.errors.get(&scene).cloned());
    let content = move || {
        doc.with(|d| {
            d.scene(scene)
                .map(|draft| draft.raw.content.0.clone())
                .unwrap_or_default()
        })
    };
    let evaluated = Memo::new(move |_| {
        doc.with(|d| {
            d.scene(scene)
                .and_then(|draft| draft.evaluated.as_ref())
                .map(|e| e.original.0.clone())
        })
    });
    let refined = move || {
        doc.with(|d| {
            d.scene(scene)
                .and_then(|draft| draft.evaluated.as_ref())
                .and_then(|e| e.refined.as_ref())
                .map(|r| r.0.clone())
                .unwrap_or_default()
        })
    };

    let set_params = move |params: Params| {
        doc.update(|d| {
            if let Some(draft) = d.scene_mut(scene) {
                draft.raw.params = params;
            }
        });
    };

    let evaluate = move || doc.update(|d| d.evaluate(scene));

    // adds and removes param rows to match the template, then evaluates
    let sync_and_evaluate = move || {
        let found = doc.with_untracked(|d| {
            let draft = d.scene(scene)?;
            // an invalid name leaves the rows alone; evaluating reports it
            let used = draft.raw.varnames().ok()?;
            Some((used, d.storyline.params.clone()))
        });
        if let Some((used, defaults)) = found {
            rows.update(|r| sync_rows(r, &used));
            set_params(rows.with_untracked(|r| to_params(r, &defaults)));
        }
        evaluate();
    };

    // a scene that was never evaluated has no edit to wait for
    if doc.with_untracked(|d| d.scene(scene).is_some_and(|x| x.evaluated.is_none())) {
        evaluate();
    }

    let on_content_settled = debounced(EDIT_DEBOUNCE, sync_and_evaluate);
    let on_keyword_settled = debounced(EDIT_DEBOUNCE, sync_and_evaluate);
    // params never add or remove rows, so a deleted row stays deleted
    let on_params_settled = debounced(EDIT_DEBOUNCE, evaluate);

    let on_content = move |ev: leptos::ev::Event| {
        let content = Template(event_target_value(&ev));
        doc.update(|d| {
            // the prompt being refined is the old text: no use waiting for it, and the
            // refiner, which shares the GPU, is freed
            d.cancel_refine(scene);
            if let Some(draft) = d.scene_mut(scene) {
                draft.raw.content = content;
            }
        });
        on_content_settled();
    };

    let keyword = move || {
        doc.with(|d| {
            d.scene(scene)
                .map(|draft| draft.raw.keyword.0.clone())
                .unwrap_or_default()
        })
    };
    // `None` until every variable has a value: the error for that is shown already
    let compiled_keyword = Memo::new(move |_| {
        doc.with(|d| {
            let draft = d.scene(scene)?;
            let compiled = draft
                .raw
                .compiled_keyword(d.storyline.params.clone())
                .ok()?;
            (!compiled.0.trim().is_empty()).then_some(compiled.0)
        })
    });
    let on_keyword = move |ev: leptos::ev::Event| {
        let keyword = Template(event_target_value(&ev));
        doc.update(|d| {
            if let Some(draft) = d.scene_mut(scene) {
                draft.raw.keyword = keyword;
            }
        });
        on_keyword_settled();
    };

    let on_params = Callback::new(move |params| {
        // edited by hand, unlike what `set_params` does when generating
        doc.update(|d| d.cancel_refine(scene));
        set_params(params);
        on_params_settled();
    });

    // catches up with edits still waiting on the debounce, then refines
    let refine = move || {
        sync_and_evaluate();
        if doc.with_untracked(|d| !d.errors.contains_key(&scene)) {
            spawn_local(refine_scene(doc, api.get_value(), scene));
        }
    };

    // same as refining: evaluate first, and stop if that fails
    let generate = move || {
        sync_and_evaluate();
        if doc.with_untracked(|d| !d.errors.contains_key(&scene)) {
            spawn_local(generate_scene(doc, senders.get_value(), scene));
        }
    };

    // from anywhere in the scene: Ctrl+Enter generates, Ctrl+Space refines
    let on_scene_key = move |ev: leptos::ev::KeyboardEvent| {
        if !ev.ctrl_key() || ev.alt_key() {
            return;
        }
        // the page saves; this scene first catches up with its debounced edits
        if is_save_key(&ev) {
            sync_and_evaluate();
            return;
        }
        let generating = match ev.code().as_str() {
            "Enter" | "NumpadEnter" => true,
            "Space" => false,
            _ => return,
        };
        ev.prevent_default();
        // holding the keys down sends once
        if ev.repeat() {
            return;
        }
        if generating {
            commit_focused(&ev);
            generate();
        } else {
            refine();
        }
    };

    let on_refined_input = move |ev: leptos::ev::Event| {
        let text = event_target_value(&ev);
        let refined = (!text.is_empty()).then_some(Compiled(text));
        doc.update(|d| {
            if let Some(e) = d
                .scene_mut(scene)
                .and_then(|draft| draft.evaluated.as_mut())
            {
                e.refined = refined;
            }
        });
    };

    let (copied, set_copied) = signal(false);
    let on_copied_expired = debounced(COPIED_NOTE, move || set_copied.set(false));
    let on_refined_click = move |_| {
        let text = refined();
        if text.is_empty() {
            return;
        }
        spawn_local(async move {
            match clipboard::copy(&text).await {
                Ok(()) => {
                    // `None` means the row is still there
                    if set_copied.try_set(true).is_none() {
                        on_copied_expired();
                    }
                }
                Err(e) => {
                    doc.try_update(|d| {
                        if d.scene(scene).is_some() {
                            d.errors.insert(scene, format!("Failed to copy: {e}"));
                        }
                    });
                }
            }
        });
    };

    let on_delete = move |_| {
        let question = match number() {
            Some(n) => format!("Delete scene #{n}?"),
            None => return,
        };
        if !window().confirm_with_message(&question).unwrap_or(false) {
            return;
        }
        picked.set(doc.with_untracked(|d| neighbour(&d.keys, scene)));
        doc.update(|d| d.remove(scene));
    };
    // a copy, since the next scene usually only changes a little; a video goes on
    // from where the one before ended
    let on_add_below = move |_| {
        doc.update(|d| {
            let draft = d
                .scene(scene)
                .map(follow_up)
                .unwrap_or_else(|| blank_draft(d.storyline.tipe));
            d.insert_after(scene, draft);
        });
        // the copy is what gets edited next
        picked.set(doc.with_untracked(|d| d.next_key.checked_sub(1)));
    };

    let (scene_copied, set_scene_copied) = signal(false);
    let on_scene_copied_expired = debounced(COPIED_NOTE, move || set_scene_copied.set(false));
    let on_copy_scene = move |_| {
        let Some(text) = doc.with_untracked(|d| d.copy_text(scene)) else {
            return;
        };
        spawn_local(async move {
            match clipboard::copy(&text).await {
                Ok(()) => {
                    if set_scene_copied.try_set(true).is_none() {
                        on_scene_copied_expired();
                    }
                }
                Err(e) => {
                    doc.try_update(|d| d.paste_error = Some(format!("Failed to copy: {e}")));
                }
            }
        });
    };

    // only the handle is draggable, so text in the inputs can still be selected
    let on_drag_start = move |ev: leptos::ev::DragEvent| {
        if let Some(transfer) = ev.data_transfer() {
            // Firefox won't start a drag without data
            let _ = transfer.set_data("text/plain", &scene.to_string());
        }
        dragging.set(Some(scene));
    };
    // a drop is only accepted if the default is prevented
    let on_drag_over = move |ev: leptos::ev::DragEvent| {
        if dragging.get_untracked().is_some() {
            ev.prevent_default();
        }
    };
    let on_drop = move |ev: leptos::ev::DragEvent| {
        if let Some(source) = dragging.get_untracked() {
            ev.prevent_default();
            dragging.set(None);
            doc.update(|d| d.move_to(source, scene));
        }
    };

    view! {
        // focusable, so the shortcut also works after clicking an empty spot
        <li
            class="inference-row"
            tabindex="-1"
            on:keydown=on_scene_key
            class:selected=move || open.get() == Some(scene)
            class:dragging=move || dragging.get() == Some(scene)
            class:in-range=in_range
            on:dragover=on_drag_over
            on:drop=on_drop
        >
            <div class="inference-head">
                <div class="scene-title">
                    <span
                        class="drag-handle"
                        title="Drag to reorder"
                        draggable="true"
                        on:dragstart=on_drag_start
                        on:dragend=move |_| dragging.set(None)
                    >
                        "⠿"
                    </span>
                    <span class="inference-idx">
                        {move || number().map(|n| format!("Scene #{n}"))}
                    </span>
                    <button class="ghost-btn grid-only" on:click=move |_| on_edit.run(scene)>
                        "Edit"
                    </button>
                </div>
                <div class="scene-title scene-actions">
                    <button
                        class="ghost-btn"
                        title="Add a copy right after this scene, and open it"
                        on:click=on_add_below
                    >
                        "Duplicate"
                    </button>
                    <button
                        class="ghost-btn"
                        title="Copy this scene, to paste in this or another storyline"
                        on:click=on_copy_scene
                    >
                        {move || if scene_copied.get() { "Copied" } else { "Copy" }}
                    </button>
                    <button
                        class="ghost-btn"
                        title="Paste the copied scene right after this one"
                        on:click=move |_| on_paste.run(scene)
                    >
                        "Paste after"
                    </button>
                    <button class="ghost-btn delete-scene" on:click=on_delete>
                        "Delete"
                    </button>
                </div>
            </div>

            <div class="scene-editor">
                <div class="scene-column editor-prompt">
                    <div class="label-row">
                        <label class="field-label">"Prompt"</label>
                        <span class="muted key-hint">
                            "Ctrl+Enter generate · Ctrl+Space refine · Ctrl+S save"
                        </span>
                    </div>
                    <textarea
                        class="panel-input tpl-textarea tpl-raw"
                        prop:value=content
                        on:input=on_content
                    ></textarea>
                    {move || error().map(|e| view! { <p class="auth-error">{e}</p> })}

                    <label class="field-label">"Keyword"</label>
                    <textarea
                        class="panel-input tpl-textarea tpl-keyword"
                        placeholder="optional, added after the prompt and never refined"
                        prop:value=keyword
                        on:input=on_keyword
                    ></textarea>
                    {move || {
                        compiled_keyword
                            .get()
                            .map(|text| view! { <p class="muted keyword-preview">"→ " {text}</p> })
                    }}

                    <details class="evaluated">
                        <summary class="field-label">"Evaluated (prompt with params filled in)"</summary>
                        <pre class="preview-json tpl-compiled">
                            {move || {
                                evaluated.get().unwrap_or_else(|| "(not evaluated)".to_string())
                            }}
                        </pre>
                    </details>

                    <div class="label-row">
                        <label class="field-label">
                            {move || if copied.get() { "Refined · copied" } else { "Refined" }}
                        </label>
                        <button
                            class="ghost-btn"
                            title="Ctrl+Space"
                            disabled=move || refining.get()
                            on:click=move |_| refine()
                        >
                            {move || if refining.get() { "Refining…" } else { "Refine" }}
                        </button>
                    </div>
                    <textarea
                        class="panel-input tpl-textarea tpl-raw"
                        placeholder="optional: used instead of the evaluated prompt"
                        readonly=move || refining.get()
                        disabled=move || evaluated.get().is_none()
                        prop:value=refined
                        on:input=on_refined_input
                        on:click=on_refined_click
                    ></textarea>

                </div>

                <div class="scene-column editor-side">
                    // what the scene looks like: its images for a video, its result for a still
                    {has_image.then(|| view! { <SceneImages doc scene api=uploads /> })}
                    {(!has_image)
                        .then(|| {
                            view! {
                                <DraftPreview
                                    doc
                                    scene
                                    on_drag_start=Callback::new(on_drag_start)
                                    on_drag_end=Callback::new(move |()| dragging.set(None))
                                />
                            }
                        })}
                    <div class="generate-bar">
                        <GenerateButton doc scene on_generate=Callback::new(move |()| generate()) />
                    </div>
                    <ArgsInput doc scene user_models />
                    <ParamEditor label="Scene params" rows on_change=on_params inherit=inherited />
                </div>
            </div>
        </li>
    }
}

fn is_save_key(ev: &leptos::ev::KeyboardEvent) -> bool {
    ev.key().eq_ignore_ascii_case("s")
}

/// Makes the focused field commit what was typed: a number box only does when it
/// loses focus.
fn commit_focused(ev: &leptos::ev::KeyboardEvent) {
    let focused: HtmlElement = event_target(ev);
    // neither call fails for an element that has focus
    let _ = focused.blur();
    let _ = focused.focus();
}

/// The parts of a storyline, one on show at a time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Scenes,
    Setup,
    Presets,
}

impl Doc {
    /// What `Setup` still lacks before anything can be generated.
    fn setup_problem(&self) -> Option<&'static str> {
        if self.storyline.workflow.is_none() {
            return Some("Choose a workflow");
        }
        let unpicked = self.meta.as_ref()?.models.iter().any(|slot| {
            self.storyline
                .models
                .get(&slot.slot)
                .is_none_or(|file| file.is_empty())
        });
        unpicked.then_some("Pick the workflow's models")
    }
}

/// The selected storyline: its scenes, its settings and the presets.
#[component]
fn StorylineView(
    doc: RwSignal<Doc>,
    api: StoredValue<WorkerApi>,
    uploads: StoredValue<UploadApi>,
    plap: StoredValue<PlapApi>,
    senders: StoredValue<Senders>,
    library: Library,
    presets: Presets,
    user_models: UserModels,
) -> impl IntoView {
    let (range, on_pick) = shared_range(doc);
    let tipe = doc.with_untracked(|d| d.storyline.tipe);
    let id = doc.with_untracked(|d| d.storyline.id.to_string());
    let dragging = RwSignal::new(None::<usize>);
    let unsaved = Memo::new(move |_| doc.with(Doc::is_unsaved));
    let saving = Memo::new(move |_| doc.with(|d| d.saving));
    let deleting = Memo::new(move |_| doc.with(|d| d.deleting));
    let sync_error = move || doc.with(|d| d.sync_error.clone());
    let workflow =
        Memo::new(move |_| doc.with(|d| d.storyline.workflow.as_ref().map(|w| w.to_string())));
    // a video scene has no step count
    let steps = Memo::new(move |_| {
        workflow
            .get()
            .filter(|_| tipe == StorylineType::T2I)
            .and_then(|name| workflow_steps(&name))
    });

    let confirmation = format!("Delete {id}? This can't be undone.");
    let on_delete = move |_| {
        if window()
            .confirm_with_message(&confirmation)
            .unwrap_or(false)
        {
            library.delete(doc);
        }
    };

    let picked = RwSignal::new(None::<usize>);
    let on_add = move |_| {
        doc.update(|d| d.insert_first(blank_draft(tipe)));
        picked.set(doc.with_untracked(|d| d.keys.first().copied()));
    };
    // reads the system clipboard, which the browser may ask permission for
    let paste = Callback::new(move |after: Option<usize>| {
        spawn_local(async move {
            let pasted = match clipboard::read().await {
                Ok(text) => doc.try_update(|d| {
                    d.paste(after, &text)?;
                    // the pasted scene is what gets opened
                    picked.try_set(d.next_key.checked_sub(1));
                    Ok(())
                }),
                Err(e) => Some(Err(format!("Failed to paste: {e}"))),
            };
            doc.try_update(|d| d.paste_error = pasted.and_then(Result::err));
        });
    });
    let paste_error = move || doc.with(|d| d.paste_error.clone());
    let save_as_open = RwSignal::new(false);
    let tab = RwSignal::new(Tab::Scenes);
    // scenes shown as a grid of their results only
    let compact = RwSignal::new(false);
    let open = Memo::new(move |_| doc.with(|d| open_scene(&d.keys, picked.get())));
    let on_open = Callback::new(move |scene| {
        picked.set(Some(scene));
        compact.set(false);
    });
    let setup_problem = Memo::new(move |_| doc.with(Doc::setup_problem));

    // Ctrl+S saves from anywhere on the page
    let save_key = window_event_listener(leptos::ev::keydown, move |ev| {
        if !ev.ctrl_key() || ev.alt_key() || !is_save_key(&ev) {
            return;
        }
        // instead of the browser's "save page"
        ev.prevent_default();
        // the dialog has its own Save
        if !save_as_open.get_untracked() {
            commit_focused(&ev);
            library.save(doc);
        }
    });
    on_cleanup(move || save_key.remove());

    view! {
        <section class="panel template-panel" data-tipe=tipe_label(tipe).to_lowercase()>
            <header class="panel-head">
                <span class="tipe-badge">{tipe_label(tipe)}</span>
                <h2 class="panel-title">{id}</h2>
                {move || workflow.get().map(|name| view! { <span class="tag">{name}</span> })}
                {move || {
                    steps
                        .get()
                        .map(|steps| {
                            view! {
                                <button
                                    type="button"
                                    class="ghost-btn step-preset"
                                    title=format!("Give every scene {steps} steps")
                                    aria-pressed=move || {
                                        doc.with(|d| d.all_have_steps(steps)).to_string()
                                    }
                                    on:click=move |_| doc.update(|d| d.set_all_steps(steps))
                                >
                                    {format!("step={steps}")}
                                </button>
                            }
                        })
                }}
                <div class="panel-actions">
                    <span class="tag" class:unsaved=move || unsaved.get()>
                        {move || if unsaved.get() { "unsaved changes" } else { "saved" }}
                    </span>
                    <button
                        class="primary-btn"
                        title="Ctrl+S"
                        disabled=move || saving.get() || deleting.get() || !unsaved.get()
                        on:click=move |_| library.save(doc)
                    >
                        {move || if saving.get() { "Saving…" } else { "Save" }}
                    </button>
                    <button
                        class="ghost-btn"
                        title="Keep a copy under another theme, name or kind"
                        disabled=move || saving.get() || deleting.get()
                        on:click=move |_| save_as_open.set(true)
                    >
                        "Save as…"
                    </button>
                    <button
                        class="ghost-btn danger"
                        disabled=move || saving.get() || deleting.get()
                        on:click=on_delete
                    >
                        {move || if deleting.get() { "Deleting…" } else { "Delete" }}
                    </button>
                </div>
            </header>

            <div class="tpl-body">
                {move || sync_error().map(|e| view! { <p class="auth-error">{e}</p> })}

                <nav class="tpl-tabs">
                    {[(Tab::Scenes, "Scenes"), (Tab::Setup, "Setup"), (Tab::Presets, "Presets")]
                        .map(|(this, label)| {
                            view! {
                                <button
                                    type="button"
                                    class="tpl-tab"
                                    aria-pressed=move || (tab.get() == this).to_string()
                                    on:click=move |_| tab.set(this)
                                >
                                    {label}
                                    {move || {
                                        (this == Tab::Setup && setup_problem.get().is_some())
                                            .then(|| view! { <span class="tab-alert">"!"</span> })
                                    }}
                                </button>
                            }
                        })}
                </nav>
                {move || {
                    setup_problem
                        .get()
                        .filter(|_| tab.get() != Tab::Setup)
                        .map(|problem| {
                            view! {
                                <p class="setup-hint">
                                    {problem} " before generating. "
                                    <button class="link-btn" on:click=move |_| tab.set(Tab::Setup)>
                                        "Open Setup"
                                    </button>
                                </p>
                            }
                        })
                }}

                // the tabs are hidden, not removed: what was typed stays, and the
                // workflow and the scenes go on loading
                <div hidden=move || tab.get() != Tab::Setup>
                    <StorylineSettings doc api plap user_models />
                </div>
                <div hidden=move || tab.get() != Tab::Presets>
                    <PresetPanel presets user_models />
                </div>
                <div hidden=move || tab.get() != Tab::Scenes>
                    <div class="workspace">
                        <aside class="workspace-side">
                            <div class="button-row">
                                <button
                                    class="ghost-btn"
                                    title="Add a blank scene at the top"
                                    on:click=on_add
                                >
                                    "+ New scene"
                                </button>
                                <button
                                    class="ghost-btn"
                                    title="Paste the copied scene at the end"
                                    on:click=move |_| paste.run(None)
                                >
                                    "Paste"
                                </button>
                                <button
                                    class="ghost-btn"
                                    title="Show only each scene's result, side by side"
                                    aria-pressed=move || compact.get().to_string()
                                    on:click=move |_| compact.update(|c| *c = !*c)
                                >
                                    "Gallery"
                                </button>
                            </div>
                            {move || paste_error().map(|e| view! { <p class="auth-error">{e}</p> })}
                            // queueing is always at hand; the presets act on the same range
                            <div class="card batch-panel">
                                <QueueRange doc senders range on_pick />
                                <details>
                                    <summary class="tpl-subtitle">"Presets on these scenes"</summary>
                                    <ApplyPreset doc presets range />
                                </details>
                            </div>
                            <SceneList doc open on_open dragging range />
                        </aside>

                        <ul class="item-list tpl-inference-list" class:compact=move || compact.get()>
                            <For
                                each=move || doc.with(|d| d.keys.clone())
                                key=|scene| *scene
                                children=move |scene| {
                                    view! {
                                        <SceneRow
                                            doc
                                            scene
                                            dragging
                                            api
                                            uploads
                                            senders
                                            user_models
                                            picked
                                            open
                                            on_edit=on_open
                                            on_paste=Callback::new(move |after| paste.run(Some(after)))
                                            range
                                        />
                                    }
                                }
                            />
                        </ul>
                    </div>
                </div>
            </div>
            <StoryDialog doc=Some(doc) library open=save_as_open />
        </section>
    }
}

#[component]
pub fn Templates(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    let account = jwt.clone();
    let preview = jwt.clone();
    let host = URL(ENV.api_local.into());
    let uploads = StoredValue::new(UploadApi::new(jwt.clone(), host.clone()));
    // one instance per API: everything goes to the local one, except refine and the
    // scenes, which go where the controls page picked. A t2i scene is queued there; an
    // i2v scene is queued on the remote one, and sent straight to the GPU server (a
    // call) from the local one
    let api_at = |base: &str| {
        PlapApi::new(
            jwt.clone(),
            URL(base.into()),
            StorageBucket(ENV.model_bucket.to_string()),
            StorageBucket(ENV.io_bucket.to_string()),
        )
    };
    let plap = StoredValue::new(api_at(ENV.api_local));
    // rebuilt when a choice changes in another tab: what is sent next goes there
    let (t2i_host, i2v_host) = (use_host(Work::T2i), use_host(Work::I2v));
    let refine_host = use_host(Work::Refine);
    let senders_for = {
        let jwt = jwt.clone();
        move |t2i: ApiHost, i2v: ApiHost| {
            let api_at = |host: ApiHost| {
                PlapApi::new(
                    jwt.clone(),
                    URL(host.url().into()),
                    StorageBucket(ENV.model_bucket.to_string()),
                    StorageBucket(ENV.io_bucket.to_string()),
                )
            };
            Senders {
                t2i: api_at(t2i),
                i2v: api_at(i2v),
                i2v_host: i2v,
            }
        }
    };
    let senders = StoredValue::new(senders_for(
        t2i_host.get_untracked(),
        i2v_host.get_untracked(),
    ));
    Effect::new(move |_| senders.set_value(senders_for(t2i_host.get(), i2v_host.get())));
    let refine_at = {
        let jwt = jwt.clone();
        move |host: ApiHost| WorkerApi::new(jwt.clone(), URL(host.url().into()))
    };
    let api = StoredValue::new(refine_at(refine_host.get_untracked()));
    Effect::new(move |_| api.set_value(refine_at(refine_host.get())));
    // a token that can't be read gets nowhere with the api, so the name doesn't matter
    let author = session::claims(&jwt)
        .map(|claims| claims.username)
        .unwrap_or_else(|| Username("user".into()));
    let presets = Presets::new(PresetApi::new(jwt.clone(), host.clone()));
    presets.refresh();
    let library = Library::new(TemplateApi::new(jwt, host), author);
    library.refresh();
    let user_models = load_user_models(plap);

    // the picker is coloured by the type of what's open
    let picked_tipe = move || {
        let selected = library.selected.get()?;
        tipe_attr(Some(Library::tipe_of(&selected)))
    };

    // the tab says which kind of storyline is open
    use_page_title(move || match library.current() {
        Some((id, doc)) => {
            let tipe = doc.with(|d| d.storyline.tipe);
            format!("[{}] {id} · Storyboard", tipe_label(tipe))
        }
        None => "Storyboard · Project-Plap".to_string(),
    });

    let new_open = RwSignal::new(false);

    // the browser asks before closing or reloading over unsaved changes
    let leaving = window_event_listener(leptos::ev::beforeunload, move |ev| {
        if library.has_unsaved() {
            ev.prevent_default();
            // what browsers that ignore `prevent_default` go by
            ev.set_return_value("unsaved changes");
        }
    });
    on_cleanup(move || leaving.remove());
    // the header's links switch pages inside the app, which the above doesn't see
    let may_leave = Callback::new(move |()| {
        !library.has_unsaved()
            || window()
                .confirm_with_message("Leave the Storyboard? Unsaved changes will be lost.")
                .unwrap_or(false)
    });

    let on_theme = move |ev: leptos::ev::Event| {
        let value = event_target_value(&ev);
        library.open_theme(Theme::try_from(value).ok());
    };

    let on_select = move |ev: leptos::ev::Event| {
        let value = event_target_value(&ev);
        library.open(StorylineId::from_file(&format!("{value}.json")));
    };

    // a file dropped outside a drop zone would make the browser open it, losing
    // unsaved edits
    let ignore_files = |ev: leptos::ev::DragEvent| {
        if image::is_file_drag(&ev) {
            ev.prevent_default();
        }
    };

    view! {
        <main class="dash" on:dragover=ignore_files on:drop=ignore_files>
            <DashBar jwt=account set_session may_leave />
            <LivePreview
                jwt=preview
                on_draft=Callback::new(move |(id, url)| library.set_preview(id, url))
            />

            <section class="dash-body wide storyboard">
                <h1>"Storyboard"</h1>

                {move || library.error.get().map(|e| view! { <p class="auth-error">{e}</p> })}

                <div class="tpl-picker">
                    <select class="panel-input tpl-select" on:change=on_theme>
                        <option value="" prop:selected=move || library.theme.get().is_none()>
                            "— choose a theme —"
                        </option>
                        <For
                            each=move || library.themes()
                            key=|theme| theme.clone()
                            children=move |theme| {
                                let this = theme.clone();
                                let label = theme.0.clone();
                                view! {
                                    <option
                                        value=theme.0
                                        prop:selected=move || {
                                            library.theme.get().as_ref() == Some(&this)
                                        }
                                    >
                                        {label}
                                    </option>
                                }
                            }
                        />
                    </select>
                    <select
                        class="panel-input tpl-select"
                        data-tipe=picked_tipe
                        disabled=move || library.theme.get().is_none()
                        on:change=on_select
                    >
                        <option value="" prop:selected=move || library.selected.get().is_none()>
                            "— choose a storyline —"
                        </option>
                        <For
                            each=move || library.ids()
                            key=|id| id.clone()
                            children=move |id| {
                                let value = id.to_string();
                                let label = id.name.0.clone();
                                let tipe = tipe_attr(Some(Library::tipe_of(&id)));
                                view! {
                                    <option
                                        value=value
                                        data-tipe=tipe
                                        prop:selected=move || {
                                            library.selected.get().as_ref() == Some(&id)
                                        }
                                    >
                                        {label}
                                    </option>
                                }
                            }
                        />
                    </select>
                    <button class="ghost-btn" on:click=move |_| new_open.set(true)>
                        "+ New…"
                    </button>
                    <StoryDialog doc=None library open=new_open />
                </div>

                {move || {
                    (library.selected.get().is_some() && library.current().is_none())
                        .then(|| view! { <p class="muted">"Loading…"</p> })
                }}

                // keyed so switching storylines remounts the view. A plain closure
                // would reuse rows whose keys match, leaving stale state behind.
                <For
                    each=move || library.current()
                    key=|(id, _)| id.clone()
                    children=move |(_, doc)| view! { <StorylineView doc api uploads plap senders library presets user_models /> }
                />
            </section>
        </main>
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sgm_workflows_take_more_steps() {
        use super::workflow_steps;
        assert_eq!(workflow_steps("anima"), Some(8));
        assert_eq!(workflow_steps("anima-highres"), Some(8));
        assert_eq!(workflow_steps("anima-sgm"), Some(30));
        assert_eq!(workflow_steps("anima-sgm-highres"), Some(30));
        assert_eq!(workflow_steps("portrait"), None);
    }

    use domain::storyboard::{inference::InferenceArgs, storyline::StorylineType};
    use pkg::types::strings::URL;

    use leptos::prelude::GetUntracked;
    use pkg::auth::claims::Username;
    use pkg::prompt::base::{Params, VarName, VarValue};

    use super::{blank_draft, follow_up, sync_rows, to_params, ParamRow};

    fn params(pairs: &[(&str, &str)]) -> Params {
        pairs
            .iter()
            .map(|(k, v)| (VarName((*k).into()), VarValue((*v).into())))
            .collect()
    }

    fn rows(pairs: &[(&str, &str)]) -> Vec<ParamRow> {
        pairs
            .iter()
            .map(|(k, v)| ParamRow::new((*k).into(), (*v).into()))
            .collect()
    }

    #[test]
    fn a_preview_goes_to_the_draft_it_was_made_from() {
        let storyline = domain::storyboard::storyline::Storyline {
            id: domain::storyboard::storyline::StorylineId::from_file("a/b.t2i.json")
                .expect("an id"),
            tipe: StorylineType::T2I,
            workflow: None,
            models: Default::default(),
            params: Default::default(),
            scenes: vec![blank_draft(StorylineType::T2I); 2],
        };
        let mut doc = super::Doc::new(storyline, None, Username("alice".into()));
        let id = doc.storyline.scenes[1].id.clone().expect("filled in");
        assert!(doc.wants_preview(&id, "https://a/1.png"));
        doc.set_preview(&id, "https://a/1.png".into());
        assert!(!doc.wants_preview(&id, "https://a/1.png"));
        assert!(doc.storyline.scenes[0].preview.is_none());
        // a copy starts without the preview, under its own id
        doc.insert_after(1, follow_up(&doc.storyline.scenes[1].clone()));
        assert!(doc.storyline.scenes[2].preview.is_none());
        assert_ne!(doc.storyline.scenes[2].id, Some(id));
    }

    #[test]
    fn a_copied_scene_is_pasted_with_its_preview_and_a_new_id() {
        let doc_of = |tipe| {
            let storyline = domain::storyboard::storyline::Storyline {
                id: domain::storyboard::storyline::StorylineId::from_file("a/b.t2i.json")
                    .expect("an id"),
                tipe,
                workflow: None,
                models: Default::default(),
                params: Default::default(),
                scenes: vec![blank_draft(tipe)],
            };
            super::Doc::new(storyline, None, Username("alice".into()))
        };
        let mut from = doc_of(StorylineType::T2I);
        let key = from.keys[0];
        from.scene_mut(key).expect("a scene").preview = Some(URL("https://a/1.png".into()));
        let text = from.copy_text(key).expect("text");

        let mut to = doc_of(StorylineType::T2I);
        to.paste(None, &text).expect("pasted");
        let pasted = &to.storyline.scenes[1];
        assert_eq!(pasted.preview, from.storyline.scenes[0].preview);
        assert!(pasted.id.is_some() && pasted.id != from.storyline.scenes[0].id);

        // only into a storyline of the same kind, and only a copied scene
        let mut video = doc_of(StorylineType::I2V);
        assert!(video.paste(None, &text).is_err());
        assert!(to.paste(None, "hello").is_err());
        assert_eq!(to.storyline.scenes.len(), 2);

        // a new scene goes first, under a key no other scene has
        let before = to.keys.clone();
        to.insert_first(blank_draft(StorylineType::T2I));
        assert_eq!(to.storyline.scenes.len(), 3);
        assert_eq!(&to.keys[1..], &before[..]);
        assert!(!before.contains(&to.keys[0]));
    }

    #[test]
    fn an_unset_row_is_left_out_when_the_storyline_has_the_value() {
        let rows = rows(&[("a", "###"), ("b", "###"), ("c", "mine"), ("d", "")]);
        let storyline = params(&[("a", "from above"), ("c", "other")]);
        // `b` has no value anywhere, so it stays as the mark of what's missing
        assert_eq!(
            to_params(&rows, &storyline),
            params(&[("b", "###"), ("c", "mine"), ("d", "")])
        );
    }

    #[test]
    fn every_used_variable_gets_a_row() {
        let mut rows = rows(&[("a", "mine"), ("gone", "###")]);
        let used = [VarName("a".into()), VarName("b".into())];
        sync_rows(&mut rows, &used);
        let keys: Vec<String> = rows.iter().map(|r| r.key.get_untracked()).collect();
        // `gone` was unset and is no longer used; `b` is new
        assert_eq!(keys, ["a", "b"]);
        assert_eq!(rows[1].value.get_untracked(), VarValue::UNSET);
    }

    fn video(first: Option<&str>, last: Option<&str>) -> super::Draft {
        let mut draft = blank_draft(StorylineType::I2V);
        if let InferenceArgs::LTX(i2v) = &mut draft.args {
            i2v.image_ref = first.map(|u| URL(u.into()));
            i2v.last_image_ref = last.map(|u| URL(u.into()));
        }
        draft
    }

    fn images(draft: &super::Draft) -> (Option<String>, Option<String>) {
        match &draft.args {
            InferenceArgs::LTX(i2v) => (
                i2v.image_ref.as_ref().map(|u| u.0.clone()),
                i2v.last_image_ref.as_ref().map(|u| u.0.clone()),
            ),
            _ => (None, None),
        }
    }

    #[test]
    fn a_video_goes_on_from_the_image_the_one_before_ended_on() {
        let next = follow_up(&video(Some("a"), Some("b")));
        assert_eq!(images(&next), (Some("b".into()), None));
    }

    #[test]
    fn without_a_last_image_the_copy_keeps_the_first() {
        let next = follow_up(&video(Some("a"), None));
        assert_eq!(images(&next), (Some("a".into()), None));
    }

    #[test]
    fn a_still_image_scene_is_copied_as_it_is() {
        let still = blank_draft(StorylineType::T2I);
        assert_eq!(images(&follow_up(&still)), (None, None));
    }
}

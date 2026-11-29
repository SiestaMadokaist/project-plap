//! MVP storyline viewer. Storylines live in memory, so a page reload throws
//! away all edits. The only backend call is refining a scene.

use std::{
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use domain::storyboard::{draft::Draft, storyline::Storyline};
use leptos::prelude::*;
use pkg::{
    auth::claims::JWT,
    prompt::{
        base::{Compiled, Params, VarName, VarValue},
        error::PromptError,
        template::Template,
    },
    types::strings::URL,
};
use serde_json::{json, Value};
use wasm_bindgen_futures::spawn_local;

use crate::{
    api::worker::WorkerApi,
    clipboard,
    components::size_input::{Size, SizeInput},
    debounce::debounced,
    env::ENV,
    session,
};

/// How long typing has to pause before a scene is re-evaluated.
const EDIT_DEBOUNCE: Duration = Duration::from_secs(1);
/// How long the "copied" note stays up.
const COPIED_NOTE: Duration = Duration::from_secs(2);

/// JSON for one scene. Built as JSON because `WorkflowId` has no public
/// constructor.
fn scene_json(content: &str, params: Value) -> Value {
    json!({
        "raw": { "content": content, "params": params },
        "evaluated": null,
        "args": {
            "tipe": "anima",
            "workflow_id": "anima-default",
            "height": 1216,
            "width": 832,
            "step": 20,
            "checkpoint": "anima.safetensors",
            "n": 1,
        },
    })
}

fn sample_storyline() -> Result<Storyline, serde_json::Error> {
    serde_json::from_value(json!({
        "id": "sample-beach",
        "params": {
            "mc": "lumine, genshin impact",
            "place": "beach, parasol, horizon",
        },
        "scenes": [
            scene_json("# opening\n%(mc), %(place), standing", json!({})),
            scene_json("%(mc), %(place), %(pose)", json!({ "pose": "sitting, smile" })),
            // `weather` is not defined anywhere, to show an evaluation error
            scene_json("%(mc), %(weather)", json!({})),
        ],
    }))
}

fn blank_draft() -> Result<Draft, serde_json::Error> {
    serde_json::from_value(scene_json("", json!({})))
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
}

impl Doc {
    fn new(storyline: Storyline) -> Self {
        let count = storyline.scenes.len();
        Self {
            storyline,
            keys: (0..count).collect(),
            next_key: count,
            errors: HashMap::new(),
        }
    }

    fn position(&self, key: usize) -> Option<usize> {
        self.keys.iter().position(|k| *k == key)
    }

    /// `None` once the scene has been deleted.
    fn scene(&self, key: usize) -> Option<&Draft> {
        self.storyline.scenes.get(self.position(key)?)
    }

    fn scene_mut(&mut self, key: usize) -> Option<&mut Draft> {
        let position = self.position(key)?;
        self.storyline.scenes.get_mut(position)
    }

    fn push(&mut self, draft: Draft) {
        self.storyline.scenes.push(draft);
        self.keys.push(self.next_key);
        self.next_key += 1;
    }

    fn remove(&mut self, key: usize) {
        if let Some(position) = self.position(key) {
            self.storyline.scenes.remove(position);
            self.keys.remove(position);
            self.errors.remove(&key);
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

/// Rows with an empty key are skipped; for duplicate keys the last row wins.
fn to_params(rows: &[ParamRow]) -> Params {
    rows.iter()
        .filter_map(|row| {
            let key = row.key.get_untracked().trim().to_string();
            (!key.is_empty()).then(|| (VarName(key), VarValue(row.value.get_untracked())))
        })
        .collect()
}

/// Matches the rows to the variables `used` by a template: drops unset rows that
/// are no longer used, and appends an unset row for each used variable that has
/// neither a row nor a value in `defaults`.
fn sync_rows(rows: &mut Vec<ParamRow>, used: &[VarName], defaults: &Params) {
    rows.retain(|row| {
        let key = row.key.get_untracked();
        let key = key.trim();
        key.is_empty()
            || row.value.get_untracked() != VarValue::UNSET
            || used.iter().any(|name| name.0 == key)
    });
    for name in used {
        let has_row = rows.iter().any(|r| r.key.get_untracked().trim() == name.0);
        let has_default = defaults.get(name).is_some_and(|v| !v.is_unset());
        if !has_row && !has_default {
            rows.push(ParamRow::new(name.0.clone(), VarValue::unset().0));
        }
    }
}

/// Key/value editor over `rows`, which the caller owns. Every edit made here
/// reports the whole map through `on_change`.
#[component]
fn ParamEditor(
    label: &'static str,
    rows: RwSignal<Vec<ParamRow>>,
    on_change: Callback<Params>,
) -> impl IntoView {
    let sync = move || on_change.run(rows.with_untracked(|r| to_params(r)));

    let on_add = move |_| rows.update(|r| r.push(ParamRow::new(String::new(), String::new())));

    view! {
        <div class="scene-column">
            <label class="field-label">{label}</label>
            <For
                each=move || rows.get()
                key=|row| row.id
                children=move |row| {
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
                                placeholder="value"
                                prop:value=move || row.value.get()
                                on:input=move |ev| {
                                    row.value.set(event_target_value(&ev));
                                    sync();
                                }
                            />
                            <button
                                class="peek-btn danger"
                                title="Remove param"
                                on:click=move |_| {
                                    rows.update(|r| r.retain(|x| x.id != row.id));
                                    sync();
                                }
                            >
                                "✕"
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

/// Storyline-wide settings: the pipeline on the left, the params shared by every
/// scene on the right.
#[component]
fn StorylineSettings(doc: RwSignal<Doc>) -> impl IntoView {
    let rows = RwSignal::new(doc.with_untracked(|d| to_rows(&d.storyline.params)));
    let on_change = Callback::new(move |params| doc.update(|d| d.storyline.params = params));

    view! {
        <div class="scene-columns">
            <div class="scene-column">
                <label class="field-label">"Pipeline"</label>
                // placeholder: the choice isn't stored or used yet
                <select class="panel-input">
                    <option>"T2I: Anima"</option>
                    <option>"I2V: LTX"</option>
                </select>
            </div>

            <div class="scene-column">
                <ParamEditor label="Storyline params" rows on_change />
                <button class="ghost-btn" on:click=move |_| doc.update(Doc::evaluate_all)>
                    "Re-evaluate all scenes"
                </button>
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
) -> impl IntoView {
    let (refining, set_refining) = signal(false);
    // placeholder: not stored in the draft or used yet
    let size = RwSignal::new(Size {
        width: 832,
        height: 1216,
    });
    let rows = RwSignal::new(doc.with_untracked(|d| {
        d.scene(scene)
            .map(|draft| to_rows(&draft.raw.params))
            .unwrap_or_default()
    }));

    let number = move || doc.with(|d| d.position(scene).map(|i| i + 1));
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
            let used = draft.raw.content.varnames().ok()?;
            Some((used, d.storyline.params.clone()))
        });
        if let Some((used, defaults)) = found {
            rows.update(|r| sync_rows(r, &used, &defaults));
            set_params(rows.with_untracked(|r| to_params(r)));
        }
        evaluate();
    };

    let on_content_settled = debounced(EDIT_DEBOUNCE, sync_and_evaluate);
    // params never add or remove rows, so a deleted row stays deleted
    let on_params_settled = debounced(EDIT_DEBOUNCE, evaluate);

    let on_content = move |ev: leptos::ev::Event| {
        let content = Template(event_target_value(&ev));
        doc.update(|d| {
            if let Some(draft) = d.scene_mut(scene) {
                draft.raw.content = content;
            }
        });
        on_content_settled();
    };

    let on_params = Callback::new(move |params| {
        set_params(params);
        on_params_settled();
    });

    // sends the evaluated prompt to the refiner and stores the reply as `refined`
    let on_refine = move |_| {
        let original = doc.with_untracked(|d| {
            d.scene(scene)
                .and_then(|draft| draft.evaluated.as_ref())
                .map(|e| e.original.clone())
        });
        let Some(original) = original else { return };
        let api = api.get_value();
        doc.update(|d| {
            d.errors.remove(&scene);
        });
        set_refining.set(true);

        // the row may be gone by the time the reply arrives, hence the `try_`s
        spawn_local(async move {
            let reply = api.refine(original.clone()).await;
            doc.try_update(|d| match reply {
                Ok(response) => {
                    let current = d
                        .scene_mut(scene)
                        .and_then(|draft| draft.evaluated.as_mut())
                        // dropped if the prompt changed meanwhile
                        .filter(|e| e.original == original);
                    if let Some(e) = current {
                        *e = e.refined(response.prompt);
                    }
                }
                Err(e) => {
                    if d.scene(scene).is_some() {
                        d.errors.insert(scene, format!("Failed to refine: {e}"));
                    }
                }
            });
            set_refining.try_set(false);
        });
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

    let on_delete = move |_| doc.update(|d| d.remove(scene));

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
        <li
            class="inference-row"
            class:dragging=move || dragging.get() == Some(scene)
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
                        {move || number().map(|n| format!("#{n}"))}
                    </span>
                </div>
                <div class="scene-title">
                    <button class="ghost-btn" on:click=move |_| evaluate()>
                        "Evaluate"
                    </button>
                    <button
                        class="ghost-btn"
                        disabled=move || refining.get() || evaluated.get().is_none()
                        on:click=on_refine
                    >
                        {move || if refining.get() { "Refining…" } else { "Refine" }}
                    </button>
                    <button class="peek-btn danger" title="Delete scene" on:click=on_delete>
                        "✕"
                    </button>
                </div>
            </div>

            <div class="scene-columns">
                <div class="scene-column">
                    <label class="field-label">"Raw"</label>
                    <textarea
                        class="panel-input tpl-textarea"
                        prop:value=content
                        on:input=on_content
                    ></textarea>

                    {move || error().map(|e| view! { <p class="auth-error">{e}</p> })}

                    <label class="field-label">"Evaluated"</label>
                    <pre class="preview-json tpl-compiled">
                        {move || evaluated.get().unwrap_or_else(|| "(not evaluated)".to_string())}
                    </pre>

                    <label class="field-label">
                        {move || if copied.get() { "Refined · copied" } else { "Refined" }}
                    </label>
                    <textarea
                        class="panel-input tpl-textarea"
                        placeholder="optional, evaluate first"
                        disabled=move || refining.get() || evaluated.get().is_none()
                        prop:value=refined
                        on:input=on_refined_input
                        on:click=on_refined_click
                    ></textarea>
                </div>

                <div class="scene-column">
                    <SizeInput size />
                    <ParamEditor label="Scene params" rows on_change=on_params />
                </div>
            </div>
        </li>
    }
}

/// The selected storyline as a list of its drafts.
#[component]
fn StorylineView(doc: RwSignal<Doc>, api: StoredValue<WorkerApi>) -> impl IntoView {
    let (error, set_error) = signal(String::new());
    let id = doc.with_untracked(|d| d.storyline.id.to_string());
    let dragging = RwSignal::new(None::<usize>);

    let on_add = move |_| match blank_draft() {
        Ok(draft) => doc.update(|d| d.push(draft)),
        Err(e) => set_error.set(format!("Failed to add a scene: {e}")),
    };

    view! {
        <section class="panel template-panel">
            <header class="panel-head">
                <h2 class="panel-title">{id}</h2>
                <span class="tag">"in memory"</span>
            </header>

            <div class="tpl-body">
                <StorylineSettings doc />

                <div class="tpl-inferences">
                    <div class="tpl-inferences-head">
                        <h3 class="tpl-subtitle">"Scenes"</h3>
                        <button class="ghost-btn" on:click=on_add>
                            "+ Add scene"
                        </button>
                    </div>
                    {move || {
                        let e = error.get();
                        (!e.is_empty()).then(|| view! { <p class="auth-error">{e}</p> })
                    }}
                    <ul class="item-list tpl-inference-list">
                        <For
                            each=move || doc.with(|d| d.keys.clone())
                            key=|scene| *scene
                            children=move |scene| {
                                view! { <SceneRow doc scene dragging api /> }
                            }
                        />
                    </ul>
                </div>
            </div>
        </section>
    }
}

#[component]
pub fn Templates(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    let api = StoredValue::new(WorkerApi::new(jwt, URL(ENV.api_base.into())));

    // storyline signals belong to this page, including the ones made in handlers
    let owner = Owner::current();
    let new_doc = move |storyline| {
        let create = || RwSignal::new(Doc::new(storyline));
        match &owner {
            Some(owner) => owner.with(create),
            None => create(),
        }
    };

    let (initial, load_error) = match sample_storyline() {
        Ok(sample) => (vec![new_doc(sample)], None),
        Err(e) => (Vec::new(), Some(format!("Failed to build the sample: {e}"))),
    };
    let docs = RwSignal::new(initial);
    let selected = RwSignal::new(None::<usize>);

    let on_select = move |ev: leptos::ev::Event| {
        selected.set(event_target_value(&ev).parse().ok());
    };

    let on_new = move |_| {
        let index = docs.with_untracked(Vec::len);
        let storyline = blank_draft().map(|draft| Storyline {
            id: format!("untitled-{index}").into(),
            scenes: vec![draft],
            params: Params::new(),
        });
        if let Ok(storyline) = storyline {
            let doc = new_doc(storyline);
            docs.update(|d| d.push(doc));
            selected.set(Some(index));
        }
    };

    let logout = move |_| {
        session::clear();
        set_session.set(None);
    };

    view! {
        <main class="dash">
            <header class="dash-bar">
                <span class="brand">
                    <span class="brand-mark">"⬡"</span>
                    <span class="brand-name">"Project-Plap"</span>
                </span>
                <nav class="dash-nav">
                    <a class="ghost-btn" href="/hq/controls">
                        "Controls"
                    </a>
                    <a class="ghost-btn" href="/hq/templates">
                        "Templates"
                    </a>
                </nav>
                <button class="ghost-btn" on:click=logout>
                    "Log out"
                </button>
            </header>

            <section class="dash-body wide">
                <h1>"Templates"</h1>

                {load_error.map(|e| view! { <p class="auth-error">{e}</p> })}

                <div class="tpl-picker">
                    <select class="panel-input tpl-select" on:change=on_select>
                        <option value="" selected=move || selected.get().is_none()>
                            "— choose a storyline —"
                        </option>
                        {move || {
                            docs
                                .with(|d| {
                                    d.iter()
                                        // ids never change, so edits don't need tracking
                                        .map(|doc| doc.with_untracked(|x| x.storyline.id.to_string()))
                                        .collect::<Vec<_>>()
                                })
                                .into_iter()
                                .enumerate()
                                .map(|(i, id)| {
                                    view! {
                                        <option
                                            value=i.to_string()
                                            selected=move || selected.get() == Some(i)
                                        >
                                            {id}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                    <button class="ghost-btn" on:click=on_new>
                        "+ New storyline"
                    </button>
                </div>

                // keyed so switching storylines remounts the view. A plain closure
                // would reuse rows whose keys match, leaving stale state behind.
                <For
                    each=move || selected.get()
                    key=|story| *story
                    children=move |story| {
                        docs.with_untracked(|d| d.get(story).copied())
                            .map(|doc| view! { <StorylineView doc api /> })
                    }
                />
            </section>
        </main>
    }
}

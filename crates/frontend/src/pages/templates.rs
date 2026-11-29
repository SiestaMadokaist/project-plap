//! MVP storyline viewer. Everything lives in memory (no backend calls yet), so
//! a page reload throws away all edits.

use domain::storyboard::{draft::Draft, storyline::Storyline};
use leptos::prelude::*;
use pkg::{
    auth::claims::JWT,
    prompt::{
        base::{Compiled, Params, VarName, VarValue},
        template::Template,
    },
};
use serde_json::{json, Value};

use crate::session;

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
}

impl Doc {
    fn new(storyline: Storyline) -> Self {
        let count = storyline.scenes.len();
        Self {
            storyline,
            keys: (0..count).collect(),
            next_key: count,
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

/// `key = value` lines, sorted because `HashMap` has no stable order.
fn format_params(params: &Params) -> String {
    if params.is_empty() {
        return "(none)".to_string();
    }
    let mut lines: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{} = {}", k.0, v.0))
        .collect();
    lines.sort();
    lines.join("\n")
}

/// One editable param. Kept apart from the `HashMap` so rows keep their order,
/// and a key can be empty or duplicated while it's being typed.
#[derive(Clone, Copy)]
struct ParamRow {
    id: usize,
    key: RwSignal<String>,
    value: RwSignal<String>,
}

impl ParamRow {
    fn new(id: usize, key: String, value: String) -> Self {
        Self {
            id,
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
        .enumerate()
        .map(|(id, (k, v))| ParamRow::new(id, k.0.clone(), v.0.clone()))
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

/// Key/value editor for one scene's params.
#[component]
fn SceneParams(docs: RwSignal<Vec<Doc>>, story: usize, scene: usize) -> impl IntoView {
    let initial = docs.with_untracked(|d| {
        d[story]
            .scene(scene)
            .map(|draft| to_rows(&draft.raw.params))
            .unwrap_or_default()
    });
    let next_id = RwSignal::new(initial.len());
    let rows = RwSignal::new(initial);

    // writes the rows back into the draft
    let sync = move || {
        let params = rows.with_untracked(|r| to_params(r));
        docs.update(|d| {
            if let Some(draft) = d[story].scene_mut(scene) {
                draft.raw.params = params;
            }
        });
    };

    let on_add = move |_| {
        let id = next_id.get_untracked();
        next_id.set(id + 1);
        rows.update(|r| r.push(ParamRow::new(id, String::new(), String::new())));
    };

    view! {
        <div class="scene-column">
            <label class="field-label">"Scene params"</label>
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

/// One `Draft`: raw template, evaluated prompt and its refinement on the left,
/// the scene's params on the right.
///
/// `story` is a position (storylines are only appended), `scene` is a [`Doc`]
/// key. `dragging` holds the key of the scene being dragged.
#[component]
fn SceneRow(
    docs: RwSignal<Vec<Doc>>,
    story: usize,
    scene: usize,
    dragging: RwSignal<Option<usize>>,
) -> impl IntoView {
    let (error, set_error) = signal(String::new());

    let number = move || docs.with(|d| d[story].position(scene).map(|i| i + 1));
    let content = move || {
        docs.with(|d| {
            d[story]
                .scene(scene)
                .map(|draft| draft.raw.content.0.clone())
                .unwrap_or_default()
        })
    };
    let evaluated = Memo::new(move |_| {
        docs.with(|d| {
            d[story]
                .scene(scene)
                .and_then(|draft| draft.evaluated.as_ref())
                .map(|e| e.original.0.clone())
        })
    });
    let refined = move || {
        docs.with(|d| {
            d[story]
                .scene(scene)
                .and_then(|draft| draft.evaluated.as_ref())
                .and_then(|e| e.refined.as_ref())
                .map(|r| r.0.clone())
                .unwrap_or_default()
        })
    };

    let on_content = move |ev: leptos::ev::Event| {
        let content = Template(event_target_value(&ev));
        docs.update(|d| {
            if let Some(draft) = d[story].scene_mut(scene) {
                draft.raw.content = content;
            }
        });
    };

    // replaces the whole `Evaluated`, so any earlier refinement is dropped
    let on_evaluate = move |_| {
        let result = docs.with_untracked(|d| {
            let doc = &d[story];
            doc.scene(scene)
                .map(|draft| draft.raw.evaluated(doc.storyline.params.clone()))
        });
        let Some(result) = result else { return };
        let (value, message) = match result {
            Ok(value) => (Some(value), String::new()),
            Err(e) => (None, format!("{e:?}")),
        };
        set_error.set(message);
        docs.update(|d| {
            if let Some(draft) = d[story].scene_mut(scene) {
                draft.evaluated = value;
            }
        });
    };

    let on_refine = move |ev: leptos::ev::Event| {
        let text = event_target_value(&ev);
        let refined = (!text.is_empty()).then_some(Compiled(text));
        docs.update(|d| {
            if let Some(e) = d[story]
                .scene_mut(scene)
                .and_then(|draft| draft.evaluated.as_mut())
            {
                e.refined = refined;
            }
        });
    };

    let on_delete = move |_| docs.update(|d| d[story].remove(scene));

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
            docs.update(|d| d[story].move_to(source, scene));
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
                    <button class="ghost-btn" on:click=on_evaluate>
                        "Evaluate"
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

                    {move || {
                        let e = error.get();
                        (!e.is_empty()).then(|| view! { <p class="auth-error">{e}</p> })
                    }}

                    <label class="field-label">"Evaluated"</label>
                    <pre class="preview-json tpl-compiled">
                        {move || evaluated.get().unwrap_or_else(|| "(not evaluated)".to_string())}
                    </pre>

                    <label class="field-label">"Refined"</label>
                    <textarea
                        class="panel-input tpl-textarea"
                        placeholder="optional, evaluate first"
                        disabled=move || evaluated.get().is_none()
                        prop:value=refined
                        on:input=on_refine
                    ></textarea>
                </div>

                <SceneParams docs story scene />
            </div>
        </li>
    }
}

/// The selected storyline as a list of its drafts.
#[component]
fn StorylineView(docs: RwSignal<Vec<Doc>>, story: usize) -> impl IntoView {
    let (error, set_error) = signal(String::new());
    let id = docs.with_untracked(|d| d[story].storyline.id.to_string());
    let dragging = RwSignal::new(None::<usize>);

    let on_add = move |_| match blank_draft() {
        Ok(draft) => docs.update(|d| d[story].push(draft)),
        Err(e) => set_error.set(format!("Failed to add a scene: {e}")),
    };

    view! {
        <section class="panel template-panel">
            <header class="panel-head">
                <h2 class="panel-title">{id}</h2>
                <span class="tag">"in memory"</span>
            </header>

            <div class="tpl-body">
                <label class="field-label">"Storyline params"</label>
                <pre class="preview-json tpl-compiled">
                    {move || docs.with(|d| format_params(&d[story].storyline.params))}
                </pre>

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
                            each=move || docs.with(|d| d[story].keys.clone())
                            key=|scene| *scene
                            children=move |scene| {
                                view! { <SceneRow docs story scene dragging /> }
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
    // unused until the template backend is wired in through `TemplateApi`
    let _ = jwt;

    let (initial, load_error) = match sample_storyline() {
        Ok(sample) => (vec![Doc::new(sample)], None),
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
            docs.update(|d| d.push(Doc::new(storyline)));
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
                                        .map(|x| x.storyline.id.to_string())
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

                {move || {
                    selected.get().map(|story| view! { <StorylineView docs story /> })
                }}
            </section>
        </main>
    }
}

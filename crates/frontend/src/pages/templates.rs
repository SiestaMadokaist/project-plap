//! MVP storyline viewer. Everything lives in memory (no backend calls yet), so
//! a page reload throws away all edits.

use domain::storyboard::{draft::Draft, storyline::Storyline};
use leptos::prelude::*;
use pkg::{
    auth::claims::JWT,
    prompt::{
        base::{Compiled, Params},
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

/// One `Draft`: raw template, evaluated prompt and its refinement.
///
/// `story` and `scene` are positions. They stay valid because storylines and
/// scenes are only ever appended.
#[component]
fn SceneRow(stories: RwSignal<Vec<Storyline>>, story: usize, scene: usize) -> impl IntoView {
    let (error, set_error) = signal(String::new());

    let draft = move || stories.with(|s| s[story].scenes[scene].clone());
    let evaluated = Memo::new(move |_| {
        stories.with(|s| {
            s[story].scenes[scene]
                .evaluated
                .as_ref()
                .map(|e| e.original.0.clone())
        })
    });

    let on_content = move |ev: leptos::ev::Event| {
        let content = Template(event_target_value(&ev));
        stories.update(|s| s[story].scenes[scene].raw.content = content);
    };

    // replaces the whole `Evaluated`, so any earlier refinement is dropped
    let on_evaluate = move |_| {
        let result = stories.with_untracked(|s| {
            let storyline = &s[story];
            storyline.scenes[scene]
                .raw
                .evaluated(storyline.params.clone())
        });
        match result {
            Ok(value) => {
                set_error.set(String::new());
                stories.update(|s| s[story].scenes[scene].evaluated = Some(value));
            }
            Err(e) => {
                set_error.set(format!("{e:?}"));
                stories.update(|s| s[story].scenes[scene].evaluated = None);
            }
        }
    };

    let on_refine = move |ev: leptos::ev::Event| {
        let text = event_target_value(&ev);
        let refined = (!text.is_empty()).then_some(Compiled(text));
        stories.update(|s| {
            if let Some(e) = s[story].scenes[scene].evaluated.as_mut() {
                e.refined = refined;
            }
        });
    };

    view! {
        <li class="inference-row">
            <div class="inference-head">
                <span class="inference-idx">{format!("#{}", scene + 1)}</span>
                <button class="ghost-btn" on:click=on_evaluate>
                    "Evaluate"
                </button>
            </div>

            <label class="field-label">"Raw"</label>
            <textarea
                class="panel-input tpl-textarea"
                prop:value=move || draft().raw.content.0
                on:input=on_content
            ></textarea>

            <label class="field-label">"Scene params"</label>
            <pre class="preview-json tpl-compiled">
                {move || format_params(&draft().raw.params)}
            </pre>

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
                prop:value=move || {
                    draft().evaluated.and_then(|e| e.refined).map(|r| r.0).unwrap_or_default()
                }
                on:input=on_refine
            ></textarea>
        </li>
    }
}

/// The selected storyline as a list of its drafts.
#[component]
fn StorylineView(stories: RwSignal<Vec<Storyline>>, story: usize) -> impl IntoView {
    let (error, set_error) = signal(String::new());
    let id = stories.with_untracked(|s| s[story].id.to_string());

    let on_add = move |_| match blank_draft() {
        Ok(draft) => stories.update(|s| s[story].scenes.push(draft)),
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
                    {move || stories.with(|s| format_params(&s[story].params))}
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
                            each=move || 0..stories.with(|s| s[story].scenes.len())
                            key=|scene| *scene
                            children=move |scene| view! { <SceneRow stories story scene /> }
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
        Ok(sample) => (vec![sample], None),
        Err(e) => (Vec::new(), Some(format!("Failed to build the sample: {e}"))),
    };
    let stories = RwSignal::new(initial);
    let selected = RwSignal::new(None::<usize>);

    let on_select = move |ev: leptos::ev::Event| {
        selected.set(event_target_value(&ev).parse().ok());
    };

    let on_new = move |_| {
        let index = stories.with_untracked(Vec::len);
        let storyline = blank_draft().map(|draft| Storyline {
            id: format!("untitled-{index}").into(),
            scenes: vec![draft],
            params: Params::new(),
        });
        if let Ok(storyline) = storyline {
            stories.update(|s| s.push(storyline));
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
                            stories
                                .with(|s| {
                                    s.iter().map(|x| x.id.to_string()).collect::<Vec<_>>()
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
                    selected.get().map(|story| view! { <StorylineView stories story /> })
                }}
            </section>
        </main>
    }
}

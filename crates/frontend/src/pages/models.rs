//! Model control. On the left, the models to pick from: by where they are, then by category. On
//! the right, the queue they go to, and its settings.

use domain::errors::DomainError;
use leptos::prelude::*;
use pkg::{auth::claims::JWT, civitai::typing::ModelCategory};
use wasm_bindgen_futures::spawn_local;

use super::plap_at;
use crate::{
    api::plap::{PlapApi, BOOTSTRAP_PREFIX},
    api_host::{use_host, ApiHost, Work},
    components::{dash_bar::DashBar, page_title::use_page_title},
    env::ENV,
    session,
};

mod saved;
mod storage;

/// Where the models on show come from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Civitai,
    S3,
    HuggingFace,
}

impl Source {
    const ALL: [Source; 3] = [Source::Civitai, Source::S3, Source::HuggingFace];

    fn label(self) -> &'static str {
        match self {
            Source::Civitai => "Civitai",
            Source::S3 => "S3",
            Source::HuggingFace => "Hugging Face",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Loras,
    DiffusionModels,
    Others,
}

impl Category {
    /// Trailing slash keeps the match tight (so `loras/` doesn't also pull in a sibling like
    /// `loras_xl/`).
    const LORAS: &'static str = "loras/";
    const DIFFUSION_MODELS: &'static str = "diffusion_models/";
    const ALL: [Category; 3] = [Category::Loras, Category::DiffusionModels, Category::Others];

    fn label(self) -> &'static str {
        match self {
            Category::Loras => "LoRAs",
            Category::DiffusionModels => "Diffusion models",
            Category::Others => "Others",
        }
    }

    /// Its folder in storage. "Others" is whatever the two named ones are not.
    fn prefix(self) -> Option<&'static str> {
        match self {
            Category::Loras => Some(Self::LORAS),
            Category::DiffusionModels => Some(Self::DIFFUSION_MODELS),
            Category::Others => None,
        }
    }

    fn of(folder: &ModelCategory) -> Self {
        match folder {
            ModelCategory::Loras => Category::Loras,
            ModelCategory::DiffusionModels => Category::DiffusionModels,
            ModelCategory::Checkpoints => Category::Others,
        }
    }
}

/// Every word typed is somewhere in the name, whatever the case. Nothing typed matches all.
fn matches_query(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    query
        .split_whitespace()
        .all(|word| name.contains(&word.to_lowercase()))
}

/// Standalone action panel: queue the [`BOOTSTRAP_PREFIX`] `-> models/` copy.
/// Sits above the "Diffusion models" list in its column.
#[component]
fn SyncBootstraps(api: PlapApi, bump_queue: WriteSignal<u32>) -> impl IntoView {
    let (status, set_status) = signal(String::new());

    let on_sync = move |_| {
        let api = api.clone();
        set_status.set("Queuing bootstraps…".to_string());
        spawn_local(async move {
            match api.cp_bootstraps().await {
                Ok(_) => {
                    set_status.set(format!("Queued {BOOTSTRAP_PREFIX} -> models/"));
                    bump_queue.update(|n| *n += 1);
                }
                Err(e) => set_status.set(format!("Bootstrap sync failed: {e}")),
            }
        });
    };

    view! {
        <section class="panel">
            <header class="panel-head">
                <h2 class="panel-title">"Bootstraps"</h2>
                <span class="panel-prefix">{format!("{BOOTSTRAP_PREFIX} -> models/")}</span>
            </header>

            {move || {
                let s = status.get();
                (!s.is_empty()).then(|| view! { <p class="panel-status">{s}</p> })
            }}

            <div class="panel-actions">
                <button class="ghost-btn" on:click=on_sync>
                    {format!("Sync {BOOTSTRAP_PREFIX} -> models/")}
                </button>
            </div>
        </section>
    }
}

/// Picks the API each kind of work is sent to, and keeps it in the browser, where the
/// Storyboard and other tabs follow it. `i2v` is also a signal: this page lists its queue.
#[component]
fn HostsPanel(i2v: RwSignal<ApiHost>) -> impl IntoView {
    let pickers = Work::ALL
        .into_iter()
        .map(|work| {
            let host = match work {
                Work::I2v => i2v,
                _ => use_host(work),
            };
            view! { <HostPicker work host /> }
        })
        .collect_view();

    view! {
        <section class="panel">
            <header class="panel-head">
                <h2 class="panel-title">"Hosts"</h2>
            </header>
            {pickers}
            <p class="muted panel-note">
                "Where the Storyboard sends its work. Text to image is queued. Image to video is queued on Remote, and sent straight to the GPU server on Local. \"In progress\" shows the image-to-video host's queue."
            </p>
        </section>
    }
}

#[component]
fn HostPicker(work: Work, host: RwSignal<ApiHost>) -> impl IntoView {
    let on_pick = move |ev: leptos::ev::Event| {
        let value = event_target_value(&ev);
        if let Some(picked) = ApiHost::ALL.into_iter().find(|h| h.label() == value) {
            work.save(picked);
            host.set(picked);
        }
    };

    view! {
        <label class="field-label">{work.label()}</label>
        <select class="panel-input" on:change=on_pick>
            {ApiHost::ALL
                .into_iter()
                .map(|option| {
                    view! {
                        <option value=option.label() prop:selected=move || host.get() == option>
                            {format!("{} · {}", option.label(), option.url())}
                        </option>
                    }
                })
                .collect_view()}
        </select>
    }
}

/// Agent commands currently in the queue of the image-to-video host. For now just
/// `action_id` + `priority`, each with a delete button.
#[component]
fn AgentCommands(
    jwt: JWT,
    host: RwSignal<ApiHost>,
    set_session: WriteSignal<Option<JWT>>,
    /// refetch trigger — bumped here on delete, and by the action panels on queue
    reload: ReadSignal<u32>,
    set_reload: WriteSignal<u32>,
) -> impl IntoView {
    let (status, set_status) = signal(String::new());

    // the host is read again whenever it changes, which also lists again
    let items = LocalResource::new({
        let jwt = jwt.clone();
        move || {
            let api = plap_at(&jwt, host.get().url());
            reload.track();
            async move { api.list_taskqueue().await }
        }
    });

    view! {
        <section class="panel">
            <header class="panel-head">
                <h2 class="panel-title">"In progress"</h2>
                <span class="panel-prefix">
                    {move || format!("agent queue · {}", host.get().label())}
                </span>
                <button
                    class="peek-btn panel-refresh"
                    title="Refresh"
                    on:click=move |_| set_reload.update(|n| *n += 1)
                >
                    "↻"
                </button>
            </header>

            {move || {
                let s = status.get();
                (!s.is_empty()).then(|| view! { <p class="panel-status">{s}</p> })
            }}

            <Suspense fallback=|| {
                view! { <p class="muted panel-note">"Loading…"</p> }
            }>
                {
                    let jwt = jwt.clone();
                    move || {
                        let jwt = jwt.clone();
                        Suspend::new(async move {
                            match items.await {
                                Ok(resp) => {
                                    let cmds = resp.commands;
                                    if cmds.is_empty() {
                                        return view! {
                                            <p class="muted panel-note">"Nothing in progress."</p>
                                        }
                                            .into_any();
                                    }
                                    let rows = cmds
                                        .into_iter()
                                        .map(|c| {
                                            let id = c.action_id.0.clone();
                                            let prio = c.priority;
                                            let stage = c.status();
                                            let on_delete = {
                                                let jwt = jwt.clone();
                                                let del = c.action_id.clone();
                                                move |_| {
                                                    let api = plap_at(
                                                        &jwt,
                                                        host.get_untracked().url(),
                                                    );
                                                    let del = del.clone();
                                                    set_status
                                                        .set(format!("Deleting {}…", del.0));
                                                    spawn_local(async move {
                                                        match api.delete_command(del).await {
                                                            Ok(_) => set_status.set(String::new()),
                                                            Err(e) => set_status
                                                                .set(format!("Delete failed: {e}")),
                                                        }
                                                        set_reload.update(|n| *n += 1);
                                                    });
                                                }
                                            };
                                            view! {
                                                <li class="cmd">
                                                    <div class="cmd-main">
                                                        <span class="cmd-id">{id}</span>
                                                        <span class="cmd-prio">
                                                            <span class="cmd-stage">{stage}</span>
                                                            {format!(" · priority {prio}")}
                                                        </span>
                                                    </div>
                                                    <button
                                                        class="peek-btn cmd-del"
                                                        title="Delete"
                                                        on:click=on_delete
                                                    >
                                                        "✕"
                                                    </button>
                                                </li>
                                            }
                                        })
                                        .collect_view();
                                    view! { <ul class="item-list cmd-list">{rows}</ul> }.into_any()
                                }
                                Err(DomainError::NotAllowed(_)) => {
                                    request_animation_frame(move || {
                                        session::clear();
                                        set_session.set(None);
                                    });
                                    view! {
                                        <p class="muted panel-note">
                                            "Session expired — returning to sign in…"
                                        </p>
                                    }
                                        .into_any()
                                }
                                Err(err) => {
                                    view! {
                                        <p class="auth-error">{format!("Failed to load: {err}")}</p>
                                    }
                                        .into_any()
                                }
                            }
                        })
                    }
                }
            </Suspense>
        </section>
    }
}

#[component]
pub fn Models(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    use_page_title(|| "Models · Project-Plap".to_string());
    let account = jwt.clone();
    let queue_jwt = jwt.clone();
    let api = plap_at(&jwt, ENV.api_remote);
    // where i2v is queued, and so whose queue is listed
    let i2v_host = use_host(Work::I2v);

    // shared refetch trigger for the agent-queue panel: queue actions in the model
    // panels and deletes in the queue panel all bump it.
    let (queue_reload, set_queue_reload) = signal(0u32);

    let source = RwSignal::new(Source::Civitai);
    let category = RwSignal::new(Category::Loras);
    let query = RwSignal::new(String::new());

    // a list is read the first time it is looked at, and then kept
    let storage_lists = Category::ALL
        .into_iter()
        .map(|of| {
            let selected = move || source.get() == Source::S3 && category.get() == of;
            let seen = Memo::new(move |prev: Option<&bool>| prev == Some(&true) || selected());
            let api = api.clone();
            view! {
                <div style:display=move || if selected() { "" } else { "none" }>
                    {move || {
                        seen.get()
                            .then(|| {
                                view! {
                                    <storage::ModelList
                                        api=api.clone()
                                        category=of
                                        query
                                        set_session
                                        bump_queue=set_queue_reload
                                    />
                                }
                            })
                    }}
                </div>
            }
        })
        .collect_view();

    let source_tabs = Source::ALL
        .into_iter()
        .map(|of| {
            view! {
                <button
                    class="ghost-btn"
                    aria-pressed=move || (source.get() == of).to_string()
                    on:click=move |_| source.set(of)
                >
                    {of.label()}
                </button>
            }
        })
        .collect_view();
    let category_tabs = Category::ALL
        .into_iter()
        .map(|of| {
            view! {
                <button
                    class="ghost-btn"
                    aria-pressed=move || (category.get() == of).to_string()
                    on:click=move |_| category.set(of)
                >
                    {of.label()}
                </button>
            }
        })
        .collect_view();

    view! {
        <main class="dash">
            <DashBar jwt=account set_session />

            <section class="dash-body wide">
                <h1>"Models"</h1>
                <div class="models-layout">
                    <div class="panel-col">
                        <nav class="tab-bar source-tabs">{source_tabs}</nav>
                        <div
                            class="model-filter"
                            style:display=move || {
                                if source.get() == Source::HuggingFace { "none" } else { "" }
                            }
                        >
                            <nav class="tab-bar">{category_tabs}</nav>
                            <input
                                class="panel-input"
                                type="search"
                                placeholder="Search by name"
                                prop:value=move || query.get()
                                on:input=move |ev| query.set(event_target_value(&ev))
                            />
                        </div>

                        <div style:display=move || {
                            if source.get() == Source::Civitai { "" } else { "none" }
                        }>
                            <saved::SavedModels
                                api=api.clone()
                                category
                                query
                                set_session
                                bump_queue=set_queue_reload
                            />
                        </div>
                        {storage_lists}
                        <section
                            class="panel"
                            style:display=move || {
                                if source.get() == Source::HuggingFace { "" } else { "none" }
                            }
                        >
                            <p class="muted panel-note">"Hugging Face is not implemented yet."</p>
                        </section>
                    </div>

                    <div class="panel-col">
                        <AgentCommands
                            jwt=queue_jwt
                            host=i2v_host
                            set_session
                            reload=queue_reload
                            set_reload=set_queue_reload
                        />
                        <SyncBootstraps api=api.clone() bump_queue=set_queue_reload />
                        <HostsPanel i2v=i2v_host />
                    </div>
                </div>
            </section>
        </main>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_wants_every_word_in_any_case() {
        assert!(matches_query("Render Studio - v2", ""));
        assert!(matches_query("Render Studio - v2", "studio RENDER"));
        assert!(!matches_query("Render Studio - v2", "studio v3"));
    }

    #[test]
    fn a_checkpoint_is_one_of_the_others() {
        assert_eq!(Category::of(&ModelCategory::Checkpoints), Category::Others);
        assert_eq!(Category::of(&ModelCategory::Loras), Category::Loras);
    }
}

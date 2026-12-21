use std::collections::HashMap;

use chrono::{Datelike, NaiveDate};
use domain::{
    billing::{DailyPriced, Priced},
    commands::compute::{ComputeCommand, ComputeInstanceID},
    errors::DomainError,
    storage::{StorageBucket, StoragePath, StoragePrefix},
};
use dto::resources::billing::BillResponse;
use leptos::prelude::*;
use pkg::{
    auth::claims::JWT,
    types::{
        money::{Amount, Idr, Usd},
        strings::URL,
        time::Timestamp,
    },
};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::spawn_local;

use crate::{
    api::plap::{PlapApi, BOOTSTRAP_PREFIX},
    api_host::{ApiHost, Work},
    components::{dash_bar::DashBar, page_title::use_page_title},
    env::ENV,
    session,
};

/// The GPU instance types the backend lets a creator spawn. `None` is the
/// template's own type.
const INSTANCE_TYPES: [&str; 2] = ["g6.xlarge", "g7e.2xlarge"];

/// The two prefixes the panels list. Trailing slash keeps the match tight
/// (so `loras/` doesn't also pull in a sibling like `loras_xl/`).
const DIFFUSION_MODELS: &str = "diffusion_models/";
const LORAS: &str = "loras/";

/// One clickable entry: every object that shares a path once the extension is
/// stripped (e.g. `…/render_studio-v2.0.{safetensors,jpg,json}`).
struct Group {
    /// stem relative to the panel prefix, e.g. `3188571/render_studio-v2.0`
    name: String,
    /// formats present, in listing order
    exts: Vec<String>,
    /// full s3 keys — one cp command is queued per key on click
    keys: Vec<String>,
}

/// What the preview modal is currently showing.
#[derive(Clone)]
struct PreviewReq {
    name: String,
    /// image sample siblings, capped at [`MAX_PREVIEW_IMAGES`]
    images: Vec<StoragePath>,
    json: Option<StoragePath>,
    /// the `.safetensors` model file, offered as a download link
    safetensors: Option<StoragePath>,
}

/// How many image samples the preview modal shows for one entry.
const MAX_PREVIEW_IMAGES: usize = 3;

/// Split a key into `(stem, ext)`. Two shapes fold onto a shorter stem so they
/// group with the model they belong to rather than forming their own entry:
/// - `<stem>.civitai.json` — the civitai sidecar
/// - `<stem>.image-<n>.png` — a generated preview sample
fn split_ext(key: &str) -> (&str, Option<String>) {
    match key.rsplit_once('.') {
        Some((rest, "json")) if rest.ends_with(".civitai") => (
            &rest[..rest.len() - ".civitai".len()],
            Some("civitai.json".into()),
        ),
        Some((rest, "png")) => match sample_stem(rest) {
            Some(stem) => (stem, Some("png".into())),
            None => (rest, Some("png".into())),
        },
        Some((stem, ext)) => (stem, Some(ext.to_ascii_lowercase())),
        None => (key, None),
    }
}

/// `foo/bar.image-3` -> `Some("foo/bar")`; the segment after `.image-` must be
/// all digits, otherwise this isn't a preview sample.
fn sample_stem(rest: &str) -> Option<&str> {
    let (stem, n) = rest.rsplit_once(".image-")?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(stem)
}

fn basename(key: &str) -> &str {
    key.rsplit_once('/').map(|(_, b)| b).unwrap_or(key)
}

/// Collapse a flat key listing into per-stem groups.
fn collapse(prefix: &str, paths: Vec<StoragePath>) -> Vec<Group> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Group> = HashMap::new();

    for p in paths {
        let key = p.0;
        let (stem, ext) = split_ext(&key);
        let stem = stem.to_string();

        let group = groups.entry(stem.clone()).or_insert_with(|| {
            order.push(stem.clone());
            Group {
                name: stem.strip_prefix(prefix).unwrap_or(&stem).to_string(),
                exts: Vec::new(),
                keys: Vec::new(),
            }
        });
        if let Some(e) = ext {
            if !group.exts.contains(&e) {
                group.exts.push(e);
            }
        }
        group.keys.push(key);
    }

    order.sort();
    order
        .into_iter()
        .filter_map(|s| groups.remove(&s))
        .collect()
}

/// Re-indent JSON to two spaces via the browser's own `JSON`. Falls back to the
/// raw text if it doesn't parse.
fn pretty_json(raw: &str) -> String {
    let parsed = match js_sys::JSON::parse(raw) {
        Ok(v) => v,
        Err(_) => return raw.to_string(),
    };
    js_sys::JSON::stringify_with_replacer_and_space(
        &parsed,
        &JsValue::NULL,
        &JsValue::from_f64(2.0),
    )
    .ok()
    .and_then(|s| s.as_string())
    .unwrap_or_else(|| raw.to_string())
}

/// A flat, recursive listing of everything under `prefix`, collapsed by stem.
/// Clicking an entry queues a `<prefix>/… -> models/…` copy for every file in it;
/// the eye button opens a preview of the image / json siblings.
/// Reused for both columns — only `title` / `prefix` differ.
#[component]
fn ModelList(
    api: PlapApi,
    title: &'static str,
    prefix: &'static str,
    set_session: WriteSignal<Option<JWT>>,
    /// bumped after a queue action so the agent-queue panel refetches
    bump_queue: WriteSignal<u32>,
) -> impl IntoView {
    let (status, set_status) = signal(String::new());
    let (preview, set_preview) = signal::<Option<PreviewReq>>(None);
    // bumped by the panel's refresh button to re-run the listing
    let (reload, set_reload) = signal(0u32);

    let items = LocalResource::new({
        let api = api.clone();
        move || {
            let api = api.clone();
            reload.track();
            async move { api.list_models(StoragePrefix(prefix.into()), true).await }
        }
    });

    let preview_data = LocalResource::new({
        let api = api.clone();
        move || {
            let api = api.clone();
            let req = preview.get();
            async move {
                match req {
                    None => Ok::<_, DomainError>(None),
                    Some(r) => api.preview(r.images, r.json, r.safetensors).await.map(Some),
                }
            }
        }
    });

    view! {
        <section class="panel">
            <header class="panel-head">
                <h2 class="panel-title">{title}</h2>
                <span class="panel-prefix">{prefix}</span>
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
                    let api = api.clone();
                    move || {
                        let api = api.clone();
                        Suspend::new(async move {
                            match items.await {
                                Ok(resp) => {
                                    let groups = collapse(prefix, resp.tree.paths);
                                    if groups.is_empty() {
                                        return view! {
                                            <p class="muted panel-note">"Nothing here."</p>
                                        }
                                        .into_any();
                                    }
                                    let rows = groups
                                        .into_iter()
                                        .map(|g| {
                                            let api = api.clone();
                                            let Group { name, exts, keys } = g;
                                            let n = keys.len();
                                            // S3 lists lexicographically, so `.image-1/2/3.png`
                                            // sort ahead of a `.jpeg` — take the first few.
                                            let img_keys: Vec<String> = keys
                                                .iter()
                                                .filter(|k| {
                                                    matches!(
                                                        split_ext(k).1.as_deref(),
                                                        Some("png" | "jpg" | "jpeg")
                                                    )
                                                })
                                                .take(MAX_PREVIEW_IMAGES)
                                                .cloned()
                                                .collect();
                                            // prefer a plain `model.json`; fall back to the
                                            // civitai sidecar.
                                            let json_key = keys
                                                .iter()
                                                .find(|k| split_ext(k).1.as_deref() == Some("json"))
                                                .or_else(|| {
                                                    keys.iter().find(|k| {
                                                        split_ext(k).1.as_deref()
                                                            == Some("civitai.json")
                                                    })
                                                })
                                                .cloned();
                                            let safetensors_key = keys
                                                .iter()
                                                .find(|k| {
                                                    split_ext(k).1.as_deref() == Some("safetensors")
                                                })
                                                .cloned();
                                            let has_preview = !img_keys.is_empty()
                                                || json_key.is_some()
                                                || safetensors_key.is_some();

                                            let q_label = name.clone();
                                            let on_click = {
                                                let api = api.clone();
                                                move |_| {
                                                    let api = api.clone();
                                                    let keys = keys.clone();
                                                    let label = q_label.clone();
                                                    set_status
                                                        .set(format!("Queuing {label} ({n})…"));
                                                    spawn_local(async move {
                                                        let mut ok = 0usize;
                                                        let mut failed: Option<String> = None;
                                                        for k in &keys {
                                                            match api
                                                                .cp_model(StoragePath(k.clone()))
                                                                .await
                                                            {
                                                                Ok(_) => ok += 1,
                                                                Err(e) => {
                                                                    failed = Some(e.to_string());
                                                                    break;
                                                                }
                                                            }
                                                        }
                                                        set_status
                                                            .set(match failed {
                                                                None => format!(
                                                                    "Queued {label} — {ok} file(s)",
                                                                ),
                                                                Some(e) => format!(
                                                                    "Failed {label} after {ok}: {e}",
                                                                ),
                                                            });
                                                        if ok > 0 {
                                                            bump_queue.update(|n| *n += 1);
                                                        }
                                                    });
                                                }
                                            };

                                            let p_name = name.clone();
                                            let on_preview = move |ev: leptos::ev::MouseEvent| {
                                                ev.stop_propagation();
                                                set_preview
                                                    .set(Some(PreviewReq {
                                                        name: p_name.clone(),
                                                        images: img_keys
                                                            .iter()
                                                            .cloned()
                                                            .map(StoragePath)
                                                            .collect(),
                                                        json: json_key.clone().map(StoragePath),
                                                        safetensors: safetensors_key
                                                            .clone()
                                                            .map(StoragePath),
                                                    }));
                                            };

                                            let tags = exts
                                                .into_iter()
                                                .map(|e| view! { <span class="tag">{e}</span> })
                                                .collect_view();

                                            view! {
                                                <li
                                                    class="item"
                                                    title="Promote to models/"
                                                    on:click=on_click
                                                >
                                                    <span class="item-name">{name}</span>
                                                    <div class="item-foot">
                                                        <span class="item-tags">{tags}</span>
                                                        {has_preview
                                                            .then(|| {
                                                                view! {
                                                                    <button
                                                                        class="peek-btn"
                                                                        title="Preview"
                                                                        on:click=on_preview
                                                                    >
                                                                        "👁"
                                                                    </button>
                                                                }
                                                            })}
                                                    </div>
                                                </li>
                                            }
                                        })
                                        .collect_view();
                                    view! { <ul class="item-list">{rows}</ul> }.into_any()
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

            {move || {
                preview
                    .get()
                    .map(|req| {
                        let name = req.name.clone();
                        let image_names: Vec<String> =
                            req.images.iter().map(|p| basename(&p.0).to_string()).collect();
                        let json_name = req.json.as_ref().map(|p| basename(&p.0).to_string());
                        view! {
                            <div
                                class="modal-scrim"
                                on:click=move |_| set_preview.set(None)
                            >
                                <div
                                    class="modal"
                                    on:click=|ev: leptos::ev::MouseEvent| ev.stop_propagation()
                                >
                                    <header class="modal-head">
                                        <span class="modal-title">{name}</span>
                                        <button
                                            class="ghost-btn"
                                            on:click=move |_| set_preview.set(None)
                                        >
                                            "Close"
                                        </button>
                                    </header>
                                    <div class="modal-body">
                                        <Suspense fallback=|| {
                                            view! { <p class="muted">"Loading…"</p> }
                                        }>
                                            {
                                                let image_names = image_names.clone();
                                                let json_name = json_name.clone();
                                                move || {
                                                let image_names = image_names.clone();
                                                let json_name = json_name.clone();
                                                Suspend::new(async move {
                                                match preview_data.await {
                                                    Ok(Some(p)) => {
                                                        let has_img = !p.image_urls.is_empty();
                                                        let has_json = p.json.is_some();
                                                        let has_dl = p.safetensors_url.is_some();
                                                        // direct-download link for the model file
                                                        // (presigned for a day, unlike the samples)
                                                        let dl = p.safetensors_url.map(|u| {
                                                            view! {
                                                                <a
                                                                    class="ghost-btn preview-dl"
                                                                    href=u
                                                                    target="_blank"
                                                                    rel="noopener"
                                                                >
                                                                    "⬇ Download .safetensors"
                                                                </a>
                                                            }
                                                        });
                                                        // one <figure> per sample, laid out in a
                                                        // fixed 3-col grid (a lone image stays 1/3 wide)
                                                        let imgs = has_img.then(|| {
                                                            let figs = p
                                                                .image_urls
                                                                .into_iter()
                                                                .zip(image_names)
                                                                .map(|(u, n)| {
                                                                    view! {
                                                                        <figure class="preview-fig">
                                                                            <figcaption class="preview-cap">
                                                                                {n}
                                                                            </figcaption>
                                                                            <img class="preview-img" src=u />
                                                                        </figure>
                                                                    }
                                                                })
                                                                .collect_view();
                                                            view! { <div class="preview-images">{figs}</div> }
                                                        });
                                                        let js = p
                                                            .json
                                                            .map(|raw| {
                                                                view! {
                                                                    <figure class="preview-fig">
                                                                        {json_name
                                                                            .map(|n| {
                                                                                view! {
                                                                                    <figcaption class="preview-cap">
                                                                                        {n}
                                                                                    </figcaption>
                                                                                }
                                                                            })}
                                                                        <pre class="preview-json">
                                                                            {pretty_json(&raw)}
                                                                        </pre>
                                                                    </figure>
                                                                }
                                                            });
                                                        view! {
                                                            <div class="preview-stack">
                                                                {dl}
                                                                {imgs}
                                                                {js}
                                                                {(!has_img && !has_json && !has_dl)
                                                                    .then(|| {
                                                                        view! {
                                                                            <p class="muted">
                                                                                "No preview available."
                                                                            </p>
                                                                        }
                                                                    })}
                                                            </div>
                                                        }
                                                            .into_any()
                                                    }
                                                    Ok(None) => {
                                                        view! {
                                                            <p class="muted">"No preview available."</p>
                                                        }
                                                            .into_any()
                                                    }
                                                    Err(e) => {
                                                        view! {
                                                            <p class="auth-error">
                                                                {format!("Preview failed: {e}")}
                                                            </p>
                                                        }
                                                            .into_any()
                                                    }
                                                }
                                                })
                                                }
                                            }
                                        </Suspense>
                                    </div>
                                </div>
                            </div>
                        }
                    })
            }}
        </section>
    }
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

/// Picks the API each kind of work is sent to, and keeps it in the browser. The
/// Storyboard reads it when it opens. `i2v` is also a signal: this page lists its queue.
#[component]
fn HostsPanel(i2v: RwSignal<ApiHost>) -> impl IntoView {
    let pickers = Work::ALL
        .into_iter()
        .map(|work| {
            let host = match work {
                Work::I2v => i2v,
                _ => RwSignal::new(work.load()),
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

/// Standalone action panel: pull a civitai model version by id into the agent
/// queue. Sits above the "In progress" queue in its column.
#[component]
fn CivitaiPull(api: PlapApi, bump_queue: WriteSignal<u32>) -> impl IntoView {
    let (status, set_status) = signal(String::new());
    let (version_id, set_version_id) = signal(String::new());

    // Enter queues a civitai -> localhost download for that model version id.
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        if ev.key() != "Enter" {
            return;
        }
        let raw = version_id.get_untracked();
        let trimmed = raw.trim();
        let id: u32 = match trimmed.parse() {
            Ok(id) if id > 0 => id,
            _ => {
                set_status.set(format!("'{trimmed}' is not a valid civitai version id"));
                return;
            }
        };
        set_status.set(format!("Queuing civitai {id}…"));
        set_version_id.set(String::new());
        let api = api.clone();
        spawn_local(async move {
            match api.cp_civitai(id).await {
                Ok(_) => {
                    set_status.set(format!("Queued civitai {id}"));
                    bump_queue.update(|n| *n += 1);
                }
                Err(e) => set_status.set(format!("civitai {id} failed: {e}")),
            }
        });
    };

    view! {
        <section class="panel">
            <header class="panel-head">
                <h2 class="panel-title">"Civitai"</h2>
                <span class="panel-prefix">"version id -> queue"</span>
            </header>

            {move || {
                let s = status.get();
                (!s.is_empty()).then(|| view! { <p class="panel-status">{s}</p> })
            }}

            <div class="panel-actions">
                <input
                    class="panel-input"
                    type="number"
                    min="1"
                    placeholder="civitai version id — press Enter"
                    prop:value=move || version_id.get()
                    on:input=move |ev| set_version_id.set(event_target_value(&ev))
                    on:keydown=on_key
                />
            </div>
        </section>
    }
}

/// An API client for the host at `url`.
fn plap_at(jwt: &JWT, url: &str) -> PlapApi {
    PlapApi::new(
        jwt.clone(),
        URL(url.to_string()),
        StorageBucket(ENV.model_bucket.to_string()),
        StorageBucket(ENV.io_bucket.to_string()),
    )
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

/// `n` with `sep` between each group of three digits: `1234567` is `1.234.567` for `'.'`.
fn grouped(n: i64, sep: char) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(c);
    }
    if n < 0 {
        out.insert(0, '-');
    }
    out
}

/// `$1,234.56`
fn usd_text(amount: Amount<Usd>) -> String {
    let cents = (amount.get() * 100.0).round() as i64;
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.abs();
    format!("{sign}${}.{:02}", grouped(cents / 100, ','), cents % 100)
}

/// `Rp 1.234.567`, whole rupiah
fn idr_text(amount: Amount<Idr>) -> String {
    format!("Rp {}", grouped(amount.rounded(), '.'))
}

/// `2026-12-20 12:00 UTC`
fn time_text(at: Timestamp) -> String {
    at.utc()
        .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|| "an unknown time".to_string())
}

/// One figure of the bill: dollars, and rupiah when it has them.
fn priced_text(priced: &Priced) -> String {
    match priced.idr {
        Some(idr) => format!("{} · {}", usd_text(priced.usd), idr_text(idr)),
        None => usd_text(priced.usd),
    }
}

/// Today, UTC (the way AWS bills), from the browser's clock.
fn today() -> NaiveDate {
    Timestamp((js_sys::Date::now() / 1000.0) as i64)
        .utc()
        .map(|t| t.date_naive())
        .unwrap_or_default()
}

/// One cell per day of the month, **from `today` back to the 1st**, which is the order the page
/// lists them in (three to a row). Today comes first even though AWS has not got its figures
/// yet (they lag a day or more): its cell is `None`, and the page says the data is still being
/// prepared, and so for every other day AWS has not reported. A bill of an earlier month (stale,
/// at the turn of the month) starts from its own last day instead.
fn day_cells(daily: &[DailyPriced], today: NaiveDate) -> Vec<(NaiveDate, Option<&DailyPriced>)> {
    let (Some(first), Some(last)) = (daily.first(), daily.last()) else {
        return Vec::new();
    };
    let same_month = |a: NaiveDate, b: NaiveDate| (a.year(), a.month()) == (b.year(), b.month());
    let newest = if same_month(today, first.date) {
        today.max(last.date)
    } else {
        last.date
    };
    let start = newest.with_day(1).unwrap_or(newest);
    let mut cells = Vec::new();
    let mut date = newest;
    while date >= start {
        cells.push((date, daily.iter().find(|day| day.date == date)));
        match date.pred_opt() {
            Some(before) => date = before,
            None => break,
        }
    }
    cells
}

/// The month's AWS bill, above the compute panel, for the owner only.
///
/// - Loads once on mount (`PlapApi::bill`); the server caches it for a day, so it is not polled
///   and has no refresh button.
/// - `NotAllowed` renders **nothing at all**, not an error: for anyone but the owner the panel
///   does not exist. Any other error is shown in the panel, like the compute panel's.
/// - Shows, in this order: `current`, `estimate`, `estimate_with_tax` (each USD, and IDR when it
///   has it: "Rp 1.234.567"), then the daily rows as a list, the ones `estimated` marked as still
///   being added to. The empty `estimate` (the 1st of the month, no day complete) says "not
///   enough days yet".
/// - **"as of <fetched_at>"** is always shown, and when `stale` is set a warning with its text
///   sits next to it: the figures are old and could not be renewed.
/// - When there is a `rate`, the line "1 USD = Rp N (<date>)" says which one the rupiah used.
#[component]
fn BillPanel(api: PlapApi) -> impl IntoView {
    let bill = LocalResource::new(move || {
        let api = api.clone();
        async move { api.bill().await }
    });

    view! {
        <Suspense fallback=|| {
            view! { <p class="muted panel-note">"Loading the bill…"</p> }
        }>
            {move || Suspend::new(async move {
                match bill.await {
                    // not for you: the panel does not exist
                    Err(DomainError::NotAllowed(_)) => ().into_any(),
                    Err(e) => {
                        view! {
                            <section class="panel bill-panel">
                                <header class="panel-head">
                                    <h2 class="panel-title">"AWS bill"</h2>
                                </header>
                                <p class="auth-error panel-note">
                                    {format!("Failed to load the bill: {e}")}
                                </p>
                            </section>
                        }
                            .into_any()
                    }
                    Ok(BillResponse(bill)) => {
                        let estimate = |label: String, figure: Option<Priced>| {
                            let text = figure
                                .map(|f| priced_text(&f))
                                .unwrap_or_else(|| "not enough days yet".to_string());
                            view! {
                                <li class="bill-row">
                                    <span class="field-label">{label}</span>
                                    <span>{text}</span>
                                </li>
                            }
                        };
                        let tax = bill.tax.0;
                        view! {
                            <section class="panel bill-panel">
                                <header class="panel-head">
                                    <h2 class="panel-title">{format!("AWS bill · {}", bill.month)}</h2>
                                    <span class="muted">
                                        {format!("as of {}", time_text(bill.fetched_at))}
                                    </span>
                                    {bill
                                        .stale
                                        .map(|why| {
                                            view! {
                                                <span class="auth-error" title=why.clone()>
                                                    {format!("stale: {why}")}
                                                </span>
                                            }
                                        })}
                                </header>
                                <ul class="bill-figures">
                                    <li class="bill-row">
                                        <span class="field-label">"So far"</span>
                                        <span>{priced_text(&bill.current)}</span>
                                    </li>
                                    {estimate("Month end".to_string(), bill.estimate)}
                                    {estimate(
                                        format!("Month end, with {tax}% tax"),
                                        bill.estimate_with_tax,
                                    )}
                                </ul>
                                {bill
                                    .rate
                                    .map(|rate| {
                                        let at = time_text(rate.fetched_at);
                                        let per = Amount::<Idr>::new(rate.rate.get())
                                            .map(idr_text)
                                            .unwrap_or_default();
                                        view! {
                                            <p class="muted panel-note">
                                                {format!("1 USD = {per} ({at})")}
                                            </p>
                                        }
                                    })}
                                <ul class="bill-daily">
                                    {day_cells(&bill.daily, today())
                                        .into_iter()
                                        .map(|(date, day)| {
                                            let title = date.to_string();
                                            let figure = match day {
                                                Some(day) => {
                                                    view! {
                                                        <span>{priced_text(&day.priced)}</span>
                                                    }
                                                        .into_any()
                                                }
                                                None => {
                                                    view! {
                                                        <span class="muted">"data still preparing…"</span>
                                                    }
                                                        .into_any()
                                                }
                                            };
                                            view! {
                                                <li class="bill-day" title=title>
                                                    <span class="field-label">
                                                        {format!("#{}", date.day())}
                                                    </span>
                                                    {figure}
                                                </li>
                                            }
                                        })
                                        .collect_view()}
                                </ul>
                            </section>
                        }
                            .into_any()
                    }
                }
            })}
        </Suspense>
    }
}

/// Launch/list/start/stop/reboot panel for the EC2 instances behind `hq`.
/// Only creators may use it; anyone else gets the backend's error.
#[component]
fn ComputePanel(api: PlapApi, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    let (status, set_status) = signal(String::new());
    // empty = the template's own type
    let (instance_type, set_instance_type) = signal(String::new());
    let (reload, set_reload) = signal(0u32);

    let items = LocalResource::new({
        let api = api.clone();
        move || {
            let api = api.clone();
            reload.track();
            async move { api.list_compute().await }
        }
    });

    let on_type_change =
        move |ev: leptos::ev::Event| set_instance_type.set(event_target_value(&ev));

    // shared by the "Launch on demand" / "Launch spot instance" buttons — uses
    // whichever instance type is selected in the picker above.
    let launch = {
        let api = api.clone();
        move |spot: bool| {
            let api = api.clone();
            let tipe = Some(instance_type.get_untracked()).filter(|t| !t.is_empty());
            let kind = if spot { "spot" } else { "on-demand" };
            set_status.set(format!("Launching {kind} instance…"));
            spawn_local(async move {
                match api.spawn_compute(tipe, spot).await {
                    Ok(dto) => set_status.set(format!("Launched {kind} {}", dto.0.id)),
                    Err(e) => set_status.set(format!("Launch failed: {e}")),
                }
                set_reload.update(|n| *n += 1);
            });
        }
    };
    let on_launch_on_demand = {
        let launch = launch.clone();
        move |_| launch(false)
    };
    let on_launch_spot = move |_| launch(true);

    // shared by the Start/Stop/Reboot buttons on every row — only the command differs.
    let dispatch = {
        let api = api.clone();
        move |id: ComputeInstanceID, command: ComputeCommand| {
            let api = api.clone();
            let label = format!("{command:?}");
            set_status.set(format!("{label} {id}…"));
            spawn_local(async move {
                match api.control_compute(id.clone(), command).await {
                    Ok(_) => set_status.set(format!("{label} sent to {id}")),
                    Err(e) => set_status.set(format!("{label} on {id} failed: {e}")),
                }
                set_reload.update(|n| *n += 1);
            });
        }
    };

    view! {
        <section class="panel compute-panel">
            <header class="panel-head">
                <h2 class="panel-title">"Compute"</h2>
                <select class="panel-input compute-region" on:change=on_type_change>
                    <option value="" selected=true>
                        "template type"
                    </option>
                    {INSTANCE_TYPES
                        .iter()
                        .map(|t| view! { <option value=*t>{*t}</option> })
                        .collect_view()}
                </select>
                <button class="ghost-btn" on:click=on_launch_on_demand>
                    "Launch on demand"
                </button>
                <button class="ghost-btn" on:click=on_launch_spot>
                    "Launch spot instance"
                </button>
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
                    let dispatch = dispatch.clone();
                    move || {
                        let dispatch = dispatch.clone();
                        Suspend::new(async move {
                            match items.await {
                                Ok(resp) => {
                                    if resp.instances.is_empty() {
                                        return view! {
                                            <p class="muted panel-note">
                                                "No instances."
                                            </p>
                                        }
                                            .into_any();
                                    }
                                    let rows = resp
                                        .instances
                                        .into_iter()
                                        .map(|inst| {
                                            let id = inst.id.clone();
                                            let is_spot = inst.is_spot;
                                            let ip = inst
                                                .ip
                                                .map(|ip| ip.to_string())
                                                .unwrap_or_else(|| "-".to_string());
                                            let meta = format!(
                                                "{} · {}{} · {ip}",
                                                inst.status,
                                                inst.tipe,
                                                if inst.is_spot { " · spot" } else { "" },
                                            );
                                            let start = {
                                                let dispatch = dispatch.clone();
                                                let id = id.clone();
                                                move |_| dispatch(id.clone(), ComputeCommand::Start)
                                            };
                                            let stop = {
                                                let dispatch = dispatch.clone();
                                                let id = id.clone();
                                                move |_| dispatch(id.clone(), ComputeCommand::Stop)
                                            };
                                            let reboot = {
                                                let dispatch = dispatch.clone();
                                                let id = id.clone();
                                                move |_| dispatch(id.clone(), ComputeCommand::Reboot)
                                            };
                                            let terminate = {
                                                let dispatch = dispatch.clone();
                                                let id = id.clone();
                                                move |_| {
                                                    dispatch(id.clone(), ComputeCommand::Terminate)
                                                }
                                            };
                                            view! {
                                                <li class="cmd">
                                                    <div class="cmd-main">
                                                        <span class="cmd-id">{id.to_string()}</span>
                                                        <span class="cmd-prio">{meta}</span>
                                                    </div>
                                                    <div class="cmd-actions">
                                                        <button class="peek-btn" on:click=start>
                                                            "Start"
                                                        </button>
                                                        // a spot instance can only be terminated
                                                        {(!is_spot)
                                                            .then(|| {
                                                                view! {
                                                                    <button class="peek-btn" on:click=stop>
                                                                        "Stop"
                                                                    </button>
                                                                }
                                                            })}
                                                        <button class="peek-btn" on:click=reboot>
                                                            "Reboot"
                                                        </button>
                                                        <button
                                                            class="peek-btn danger"
                                                            on:click=terminate
                                                        >
                                                            "Terminate"
                                                        </button>
                                                    </div>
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
pub fn Controls(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    use_page_title(|| "Controls · Project-Plap".to_string());
    let account = jwt.clone();
    let queue_jwt = jwt.clone();
    let api = plap_at(&jwt, ENV.api_remote);
    // where i2v is queued, and so whose queue is listed
    let i2v_host = RwSignal::new(Work::I2v.load());

    // shared refetch trigger for the agent-queue panel: queue actions in the model
    // panels and deletes in the queue panel all bump it.
    let (queue_reload, set_queue_reload) = signal(0u32);

    view! {
        <main class="dash">
            <DashBar jwt=account set_session />

            <section class="dash-body wide">
                <h1>"Controls"</h1>
                <BillPanel api=api.clone() />
                <ComputePanel api=api.clone() set_session />
                <div class="panels">
                    <div class="panel-col">
                        <HostsPanel i2v=i2v_host />
                        <SyncBootstraps api=api.clone() bump_queue=set_queue_reload />
                        <ModelList
                            api=api.clone()
                            title="Diffusion models"
                            prefix=DIFFUSION_MODELS
                            set_session
                            bump_queue=set_queue_reload
                        />
                    </div>
                    <div class="panel-col">
                        <ModelList
                            api=api.clone()
                            title="LoRAs"
                            prefix=LORAS
                            set_session
                            bump_queue=set_queue_reload
                        />
                    </div>
                    <div class="panel-col">
                        <CivitaiPull api=api.clone() bump_queue=set_queue_reload />
                        <AgentCommands
                            jwt=queue_jwt
                            host=i2v_host
                            set_session
                            reload=queue_reload
                            set_reload=set_queue_reload
                        />
                    </div>
                </div>
            </section>
        </main>
    }
}

#[cfg(test)]
mod tests {
    use pkg::types::{
        money::{Amount, Idr, Usd},
        time::Timestamp,
    };

    use chrono::NaiveDate;
    use domain::billing::{DailyPriced, Priced};

    use super::{day_cells, grouped, idr_text, time_text, usd_text};

    #[test]
    fn digits_are_grouped_by_three() {
        assert_eq!(grouped(0, '.'), "0");
        assert_eq!(grouped(999, '.'), "999");
        assert_eq!(grouped(1_000, '.'), "1.000");
        assert_eq!(grouped(1_234_567, '.'), "1.234.567");
        assert_eq!(grouped(-1_234, ','), "-1,234");
    }

    #[test]
    fn dollars_have_cents_and_rupiah_are_whole() {
        assert_eq!(usd_text(Amount::<Usd>::new(1234.5).unwrap()), "$1,234.50");
        assert_eq!(usd_text(Amount::<Usd>::new(0.05).unwrap()), "$0.05");
        assert_eq!(
            idr_text(Amount::<Idr>::new(1_234_567.4).unwrap()),
            "Rp 1.234.567"
        );
    }

    #[test]
    fn a_time_is_said_in_utc() {
        assert_eq!(time_text(Timestamp(1_797_768_000)), "2026-12-20 12:00 UTC");
    }

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    fn day(d: u32) -> DailyPriced {
        DailyPriced {
            date: date(d),
            priced: Priced {
                usd: Amount::<Usd>::new(1.0).unwrap(),
                idr: None,
            },
            estimated: false,
        }
    }

    #[test]
    fn the_days_run_from_today_back_to_the_first_and_today_may_be_missing() {
        // AWS has reported the 1st to the 18th; it is the 20th
        let daily: Vec<DailyPriced> = (1..=18).map(day).collect();
        let cells = day_cells(&daily, date(20));
        let dates: Vec<u32> = cells
            .iter()
            .map(|(d, _)| d.format("%d").to_string().parse().unwrap())
            .collect();
        assert_eq!(dates, (1..=20).rev().collect::<Vec<_>>());
        assert!(cells[0].1.is_none() && cells[1].1.is_none());
        assert!(cells[2].1.is_some());
    }

    #[test]
    fn a_bill_of_an_earlier_month_starts_from_its_own_last_day() {
        let daily: Vec<DailyPriced> = (1..=31).map(day).collect();
        let january = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let cells = day_cells(&daily, january);
        assert_eq!(cells.len(), 31);
        assert_eq!(cells[0].0, date(31));
        assert!(day_cells(&[], january).is_empty());
    }
}

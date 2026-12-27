//! The models in our own storage, listed by category. A click queues a copy onto the box.

use std::collections::HashMap;

use domain::{
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
};
use leptos::prelude::*;
use pkg::auth::claims::JWT;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::spawn_local;

use super::{matches_query, Category};
use crate::{
    api::plap::{PlapApi, BOOTSTRAP_PREFIX},
    session,
};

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

/// Whether a key belongs under "Others": it is in neither of the two named categories' folders,
/// nor among the bootstraps.
fn is_other(key: &str) -> bool {
    !(key.starts_with(Category::LORAS)
        || key.starts_with(Category::DIFFUSION_MODELS)
        || key.starts_with(BOOTSTRAP_PREFIX))
}

/// The keys of one category. "Others" lists the whole tree and leaves the rest out: the api gives
/// at most 1,000 keys a listing, and the owner's models are fewer.
async fn keys_of(api: &PlapApi, category: Category) -> Result<Vec<StoragePath>, DomainError> {
    let prefix = category.prefix().unwrap_or_default();
    let resp = api.list_models(StoragePrefix(prefix.into()), true).await?;
    let mut paths = resp.tree.paths;
    if category == Category::Others {
        paths.retain(|p| is_other(&p.0));
    }
    Ok(paths)
}

/// A flat, recursive listing of everything under `prefix`, collapsed by stem.
/// Clicking an entry queues a `<prefix>/… -> models/…` copy for every file in it;
/// the eye button opens a preview of the image / json siblings.
#[component]
pub fn ModelList(
    api: PlapApi,
    category: Category,
    /// what was typed in the search box: entries that don't match are hidden
    query: RwSignal<String>,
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
            async move { keys_of(&api, category).await }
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
                <h2 class="panel-title">{category.label()}</h2>
                <span class="panel-prefix">"click to queue a copy"</span>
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
                                Ok(paths) => {
                                    let prefix = category.prefix().unwrap_or_default();
                                    let groups = collapse(prefix, paths);
                                    if groups.is_empty() {
                                        return view! {
                                            <p class="muted panel-note">"Nothing here."</p>
                                        }
                                        .into_any();
                                    }
                                    let names: Vec<String> =
                                        groups.iter().map(|g| g.name.clone()).collect();
                                    let none_match = move || {
                                        let typed = query.get();
                                        (!names.iter().any(|n| matches_query(n, &typed)))
                                            .then(|| {
                                                view! {
                                                    <p class="muted panel-note">"No match."</p>
                                                }
                                            })
                                    };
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

                                            let filtered_by = name.clone();
                                            let shown = move || {
                                                if matches_query(&filtered_by, &query.get()) {
                                                    ""
                                                } else {
                                                    "none"
                                                }
                                            };

                                            view! {
                                                <li
                                                    class="item"
                                                    title="Promote to models/"
                                                    style:display=shown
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
                                    view! {
                                        {none_match}
                                        <ul class="item-list">{rows}</ul>
                                    }
                                        .into_any()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn others_leaves_out_the_named_categories_and_the_bootstraps() {
        for key in [
            "loras/a.safetensors",
            "diffusion_models/1/b.safetensors",
            "setup/minimax/c.json",
        ] {
            assert!(!is_other(key), "{key}");
        }
        for key in [
            "checkpoints/a.safetensors",
            "loras_xl/b.safetensors",
            "readme.txt",
        ] {
            assert!(is_other(key), "{key}");
        }
    }
}

//! Try a model on an Ollama server: a system prompt, a user prompt, and an image. All but the
//! image can be saved as a recipe.

mod recipes;

use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine};
use domain::recipe::Recipe;
use gloo_storage::{LocalStorage, Storage};
use leptos::prelude::*;
use pkg::{auth::claims::JWT, types::strings::URL};
use serde::{de::DeserializeOwned, Serialize};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{File, FileList, HtmlInputElement};

use self::recipes::{Form, RecipeBar};
use crate::{
    api::{
        ollama::{self, Generate, DEFAULT_HOST},
        recipe::RecipeApi,
    },
    cancel::Cancel,
    clipboard,
    components::{dash_bar::DashBar, page_title::use_page_title},
    debounce::debounced,
    env::ENV,
    session,
    stored::use_stored,
};

const HOST_KEY: &str = "plap.ollama_host";
const SYSTEM_KEY: &str = "plap.ollama_system";
const PROMPT_KEY: &str = "plap.ollama_prompt";
const THINK_KEY: &str = "plap.ollama_think";
const STREAM_KEY: &str = "plap.ollama_stream";

/// How long the copy button says that it has.
const COPIED_FOR: Duration = Duration::from_secs(2);

/// What is kept under `key`, or `default`.
fn load<T: DeserializeOwned>(key: &str, default: T) -> T {
    LocalStorage::get(key).unwrap_or(default)
}

/// Keeps `new` under `key`, and shows it through `value`.
fn keep<T: Serialize + Send + Sync + 'static>(key: &str, value: RwSignal<T>, new: T) {
    // storage can be full or blocked, and then it just isn't kept
    let _ = LocalStorage::set(key, &new);
    value.set(new);
}

/// `key` as `username`'s own, so that another who signs in on this browser isn't shown it.
///
/// PARKED(ollama-prompts): kept in the browser, where the next user can still read it with
/// the developer tools.
fn user_key(username: &str, key: &str) -> String {
    format!("{username}.{key}")
}

/// Why nothing can be sent yet, in words for under the button.
fn missing(model: &str, prompt: &str, has_image: bool) -> Option<&'static str> {
    if model.is_empty() {
        Some("Pick a model to send.")
    } else if prompt.trim().is_empty() && !has_image {
        Some("Type a user prompt or add an image to send.")
    } else {
        None
    }
}

#[derive(Clone)]
struct Attached {
    name: String,
    /// a `data:` url
    url: String,
}

/// The base64 part of a `data:` url, which is what Ollama takes.
fn payload_of(url: &str) -> String {
    url.split_once(',')
        .map(|(_, data)| data.to_string())
        .unwrap_or_default()
}

async fn data_url(file: &File) -> Option<String> {
    let buffer = JsFuture::from(file.array_buffer()).await.ok()?;
    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
    Some(format!(
        "data:{};base64,{}",
        file.type_(),
        STANDARD.encode(bytes)
    ))
}

#[component]
pub fn Ollama(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    use_page_title(|| "Ollama · Project-Plap".to_string());

    let host = use_stored(HOST_KEY, || load(HOST_KEY, DEFAULT_HOST.to_string()));
    let models = RwSignal::new(Vec::<String>::new());
    let model = RwSignal::new(String::new());
    let listing = RwSignal::new(false);
    let list_error = RwSignal::new(None::<String>);
    // counts the listings, so that a slow reply from an earlier host is dropped
    let latest = StoredValue::new(0u32);

    // a token that can't be read is one the API refuses as well
    let username = session::claims(&jwt)
        .map(|claims| claims.username.to_string())
        .unwrap_or_default();
    let system_key = StoredValue::new(user_key(&username, SYSTEM_KEY));
    let prompt_key = StoredValue::new(user_key(&username, PROMPT_KEY));
    let system = use_stored(system_key.get_value(), move || {
        system_key.with_value(|key| load(key, String::new()))
    });
    let prompt = use_stored(prompt_key.get_value(), move || {
        prompt_key.with_value(|key| load(key, String::new()))
    });
    let think = use_stored(THINK_KEY, || load(THINK_KEY, false));
    let stream = use_stored(STREAM_KEY, || load(STREAM_KEY, false));
    let image = RwSignal::new(None::<Attached>);
    // counts the picks, so that a file that is slow to read doesn't replace a later one
    let picked = StoredValue::new(0u32);
    let reading = RwSignal::new(false);
    let over = RwSignal::new(false);

    let recipe_api = StoredValue::new(RecipeApi::new(jwt.clone(), URL(ENV.api_local.into())));
    // the recipe the form was filled from
    let loaded = RwSignal::new(None::<Recipe>);
    let form = Form {
        model,
        system,
        prompt,
        think,
        stream,
        system_key,
        prompt_key,
    };

    let running = RwSignal::new(None::<Cancel>);
    let answer = RwSignal::new(String::new());
    // whether the last request was answered to the end
    let answered = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);

    let list_models = move || {
        let id = latest.get_value().wrapping_add(1);
        latest.set_value(id);
        listing.set(true);
        list_error.set(None);
        let from = host.get_untracked();
        spawn_local(async move {
            let reply = ollama::models(&from).await;
            if latest.try_get_value() != Some(id) {
                return;
            }
            // a recipe's model stays picked, whether or not this host has it
            let wanted = loaded
                .try_get_untracked()
                .flatten()
                .map(|recipe| recipe.model_name);
            match reply {
                Ok(listed) => {
                    let kept = model
                        .try_get_untracked()
                        .filter(|chosen| listed.contains(chosen) || wanted.as_ref() == Some(chosen))
                        .or_else(|| listed.first().cloned())
                        .unwrap_or_default();
                    models.try_set(listed);
                    model.try_set(kept);
                }
                Err(e) => {
                    models.try_set(Vec::new());
                    model.try_set(wanted.unwrap_or_default());
                    list_error.try_set(Some(format!("Failed to list the models: {e}")));
                }
            }
            listing.try_set(false);
        });
    };
    // on arrival, and whenever the host changes
    Effect::new(move |_| {
        host.track();
        list_models();
    });

    let on_host = move |ev: leptos::ev::Event| keep(HOST_KEY, host, event_target_value(&ev));

    let next_pick = move || {
        let id = picked.get_value().wrapping_add(1);
        picked.set_value(id);
        id
    };

    // the first of `files` takes the place of the image there was
    let attach = move |files: Option<FileList>| {
        let Some(file) = files.and_then(|files| files.get(0)) else {
            return;
        };
        if !file.type_().starts_with("image/") {
            error.set(Some(format!("{} isn't an image", file.name())));
            return;
        }
        let id = next_pick();
        reading.set(true);
        error.set(None);
        spawn_local(async move {
            let url = data_url(&file).await;
            if picked.try_get_value() != Some(id) {
                return;
            }
            match url {
                Some(url) => {
                    image.try_set(Some(Attached {
                        name: file.name(),
                        url,
                    }));
                }
                None => {
                    error.try_set(Some(format!("Couldn't read {}", file.name())));
                }
            }
            reading.try_set(false);
        });
    };

    let remove = move || {
        next_pick();
        reading.set(false);
        image.set(None);
    };

    let on_pick = move |ev: leptos::ev::Event| {
        let input: HtmlInputElement = event_target(&ev);
        attach(input.files());
        // otherwise picking the same file again isn't a change
        input.set_value("");
    };
    let on_drag_over = move |ev: leptos::ev::DragEvent| {
        ev.prevent_default();
        over.set(true);
    };
    let on_drop = move |ev: leptos::ev::DragEvent| {
        ev.prevent_default();
        over.set(false);
        attach(ev.data_transfer().and_then(|t| t.files()));
    };

    let why_not =
        move || model.with(|model| prompt.with(|p| missing(model, p, image.with(Option::is_some))));
    let can_send = move || running.with(Option::is_none) && !reading.get() && why_not().is_none();

    let copied = RwSignal::new(false);
    let on_copied_expired = debounced(COPIED_FOR, move || {
        copied.try_set(false);
    });
    let copy = move |_| {
        let text = answer.get_untracked();
        spawn_local(async move {
            match clipboard::copy(&text).await {
                Ok(()) => {
                    // `None` means the page is still there
                    if copied.try_set(true).is_none() {
                        on_copied_expired();
                    }
                }
                Err(e) => {
                    error.try_set(Some(format!("Failed to copy: {e}")));
                }
            }
        });
    };

    let send = move || {
        if !can_send() {
            return;
        }
        let payload = Generate {
            model: model.get_untracked(),
            system: Some(system.get_untracked()).filter(|s| !s.trim().is_empty()),
            prompt: prompt.get_untracked(),
            images: image
                .with_untracked(|image| image.iter().map(|i| payload_of(&i.url)).collect()),
            think: think.get_untracked(),
            stream: stream.get_untracked(),
        };
        let to = host.get_untracked();
        let cancel = Cancel::new();
        running.set(Some(cancel.clone()));
        answer.set(String::new());
        answered.set(false);
        copied.set(false);
        error.set(None);
        spawn_local(async move {
            let id = cancel.id();
            // not once stopped, or when the page is gone: nobody is waiting for this one
            let waiting = move || {
                running
                    .try_with_untracked(|r| r.as_ref().map(Cancel::id) == Some(id))
                    .unwrap_or(false)
            };
            let reply = ollama::generate(&to, &payload, &cancel.signal(), |chunk| {
                if waiting() {
                    answer.try_update(|text| text.push_str(&chunk.response));
                }
            })
            .await;
            if !waiting() {
                return;
            }
            match reply {
                Ok(()) => {
                    answered.try_set(true);
                }
                Err(e) => {
                    error.try_set(Some(e.to_string()));
                }
            }
            running.try_set(None);
        });
    };

    let stop = move || {
        if let Some(cancel) = running.try_get_untracked().flatten() {
            cancel.abort();
            running.try_set(None);
        }
    };
    on_cleanup(stop);

    // Ctrl+Enter (⌘+Enter) sends from anywhere on the page
    let keys = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Enter" && (ev.ctrl_key() || ev.meta_key()) {
            ev.prevent_default();
            send();
        }
    });
    on_cleanup(move || keys.remove());

    view! {
        <main class="dash">
            <DashBar jwt set_session />

            <section class="dash-body wide">
                <h1>"Ollama"</h1>

                <div class="ollama-form">
                    <RecipeBar api=recipe_api form loaded />

                    <label class="field">
                        <span class="field-label">"Host"</span>
                        <input
                            class="panel-input"
                            placeholder=DEFAULT_HOST
                            prop:value=move || host.get()
                            on:change=on_host
                        />
                    </label>

                    <div class="ollama-split">
                        <div class="ollama-col">
                            <div class="field">
                                <span class="field-label">"Model"</span>
                                <div class="ollama-row">
                                    <select
                                        class="panel-input"
                                        aria-label="Model"
                                        on:change=move |ev| model.set(event_target_value(&ev))
                                    >
                                        // such as a recipe's, saved on another host
                                        {move || {
                                            let chosen = model.get();
                                            let missing = !chosen.is_empty()
                                                && !models.with(|m| m.contains(&chosen));
                                            missing
                                                .then(|| {
                                                    view! {
                                                        <option value=chosen.clone() prop:selected=true>
                                                            {format!("{chosen} (not on this host)")}
                                                        </option>
                                                    }
                                                })
                                        }}
                                        <For
                                            each=move || models.get()
                                            key=|name| name.clone()
                                            children=move |name| {
                                                let value = name.clone();
                                                let label = name.clone();
                                                view! {
                                                    <option
                                                        value=value
                                                        prop:selected=move || model.with(|m| m == &name)
                                                    >
                                                        {label}
                                                    </option>
                                                }
                                            }
                                        />
                                    </select>
                                    <button
                                        class="ghost-btn"
                                        disabled=move || listing.get()
                                        on:click=move |_| list_models()
                                    >
                                        {move || if listing.get() { "Loading…" } else { "Refresh" }}
                                    </button>
                                </div>
                            </div>
                            {move || list_error.get().map(|e| view! { <p class="auth-error">{e}</p> })}
                            {move || {
                                (!listing.get() && list_error.with(Option::is_none)
                                    && models.with(Vec::is_empty))
                                    .then(|| view! { <p class="muted">"This host has no models."</p> })
                            }}

                            <div class="field">
                                <span class="field-label">"Image"</span>
                                <label
                                    class="dropzone ollama-drop"
                                    class:over=move || over.get()
                                    on:dragover=on_drag_over
                                    on:dragleave=move |_| over.set(false)
                                    on:drop=on_drop
                                >
                                    {move || match image.get() {
                                        Some(image) => view! { <img src=image.url alt=image.name /> }.into_any(),
                                        None => view! { <span>"Drop an image, or click to pick one"</span> }.into_any(),
                                    }}
                                    <input type="file" accept="image/*" on:change=on_pick />
                                </label>
                                <Show when=move || image.with(Option::is_some) || reading.get()>
                                    <button class="link-btn" on:click=move |_| remove()>
                                        "Remove"
                                    </button>
                                </Show>
                            </div>

                            <div class="ollama-row ollama-send">
                                <button
                                    class="primary-btn"
                                    title="Ctrl+Enter"
                                    disabled=move || !can_send()
                                    on:click=move |_| send()
                                >
                                    {move || {
                                        if running.with(Option::is_some) { "Waiting…" } else { "Send" }
                                    }}
                                </button>
                                <Show when=move || running.with(Option::is_some)>
                                    <button class="ghost-btn" on:click=move |_| stop()>
                                        "Stop"
                                    </button>
                                </Show>
                            </div>

                            <p class="muted key-hint">
                                {move || {
                                    why_not().unwrap_or("Ctrl+Enter sends · Ctrl+S saves the recipe")
                                }}
                            </p>

                            <label class="field">
                                <span class="field-label">"System prompt"</span>
                                <textarea
                                    class="panel-input tpl-textarea"
                                    prop:value=move || system.get()
                                    on:input=move |ev| {
                                        system_key
                                            .with_value(|key| keep(key, system, event_target_value(&ev)))
                                    }
                                />
                            </label>

                            <label class="field">
                                <span class="field-label">"User prompt"</span>
                                <textarea
                                    class="panel-input tpl-textarea tpl-raw"
                                    prop:value=move || prompt.get()
                                    on:input=move |ev| {
                                        prompt_key
                                            .with_value(|key| keep(key, prompt, event_target_value(&ev)))
                                    }
                                />
                            </label>

                            <div class="ollama-row">
                                <label class="ollama-flag">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || think.get()
                                        on:change=move |ev| keep(THINK_KEY, think, event_target_checked(&ev))
                                    />
                                    "Think"
                                </label>
                                <label class="ollama-flag">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || stream.get()
                                        on:change=move |ev| keep(STREAM_KEY, stream, event_target_checked(&ev))
                                    />
                                    "Stream"
                                </label>
                            </div>
                        </div>

                        <div class="ollama-col">
                            <div class="ollama-row ollama-output-head">
                                <span class="field-label">"Output"</span>
                                // not while it is still being written
                                <Show when=move || {
                                    running.with(Option::is_none) && !answer.with(String::is_empty)
                                }>
                                    <button class="ghost-btn" on:click=copy>
                                        {move || if copied.get() { "Copied" } else { "Copy" }}
                                    </button>
                                </Show>
                            </div>
                            {move || {
                                let empty = answer.with(String::is_empty);
                                let note = if !empty {
                                    None
                                } else if running.with(Option::is_some) {
                                    Some("Waiting for the answer…")
                                } else if answered.get() {
                                    Some("The model answered with nothing.")
                                } else {
                                    error.with(Option::is_none).then_some("The answer shows here.")
                                };
                                note.map(|note| view! { <p class="muted">{note}</p> })
                            }}
                            {move || error.get().map(|e| view! { <p class="auth-error">{e}</p> })}
                            <Show when=move || !answer.with(String::is_empty)>
                                <div class="ollama-answer">{move || answer.get()}</div>
                            </Show>
                        </div>
                    </div>
                </div>
            </section>
        </main>
    }
}

#[cfg(test)]
mod tests {
    use super::{missing, payload_of, user_key};

    #[test]
    fn what_is_missing_is_said() {
        assert!(missing("", "hi", false).is_some());
        assert!(missing("m", " ", false).is_some());
        assert_eq!(missing("m", "", true), None);
        assert_eq!(missing("m", "hi", false), None);
    }

    #[test]
    fn each_user_has_their_own_key() {
        assert_eq!(
            user_key("alice", "plap.ollama_prompt"),
            "alice.plap.ollama_prompt"
        );
    }

    #[test]
    fn only_the_base64_is_sent() {
        assert_eq!(payload_of("data:image/png;base64,aGk="), "aGk=");
        assert_eq!(payload_of("nonsense"), "");
    }
}

//! A small panel at the bottom right showing the latest generated file the server
//! announced. It can be minimized or closed, and stays out of the way until the
//! first file.

use std::time::Duration;

use domain::storyboard::inference::Medium;
use dto::resources::ws::ServerMessage;
use gloo_storage::{LocalStorage, Storage};
use leptos::prelude::*;
use pkg::auth::claims::JWT;
use wasm_bindgen_futures::{spawn_local, JsFuture};

use crate::{debounce::debounced, env::ENV, media::is_output, notifications};

/// A file is announced when its upload starts, not once it's there.
const UPLOAD_DELAY: Duration = Duration::from_secs(2);
/// A large file may take longer than that: how often loading it is tried again.
const RETRIES: u32 = 5;
const AUTOPLAY_KEY: &str = "plap.preview.autoplay";

#[derive(Debug, Clone, PartialEq)]
struct Item {
    url: String,
    medium: Medium,
    /// counts the announcements, so that each one loads afresh, from the start
    seq: u32,
}

/// Plays `video`, without sound if the browser won't start it with sound.
fn play(video: web_sys::HtmlVideoElement) {
    spawn_local(async move {
        let Ok(started) = video.play() else { return };
        if JsFuture::from(started).await.is_err() {
            video.set_muted(true);
            // still refused: the play button is there
            let _ = video.play();
        }
    });
}

#[component]
fn Media(item: Item, autoplay: RwSignal<bool>) -> impl IntoView {
    let attempt = RwSignal::new(0_u32);
    let failed = RwSignal::new(false);
    let video = NodeRef::<leptos::html::Video>::new();
    let retry = debounced(UPLOAD_DELAY, move || attempt.update(|a| *a += 1));
    let on_error = move || {
        if attempt.get_untracked() < RETRIES {
            retry();
        } else {
            failed.set(true);
        }
    };
    // a changed address, so a failed load isn't answered from the cache
    let url = item.url.clone();
    let src = move || match attempt.get() {
        0 => url.clone(),
        n => format!("{url}?retry={n}"),
    };
    // switching autoplay on starts the video on show
    Effect::new(move |_| {
        if let (true, Some(video)) = (autoplay.get(), video.get()) {
            play(video);
        }
    });

    let media = match item.medium {
        Medium::Video => view! {
            <video
                node_ref=video
                src=src
                controls=true
                loop=true
                playsinline=true
                preload="auto"
                on:error=move |_| on_error()
                on:loadeddata=move |_| {
                    if let (true, Some(video)) = (autoplay.get_untracked(), video.get_untracked()) {
                        play(video);
                    }
                }
            ></video>
        }
        .into_any(),
        Medium::Image => view! {
            <a href=item.url.clone() target="_blank" rel="noopener" title="Open original">
                <img src=src alt="Latest generated file" on:error=move |_| on_error() />
            </a>
        }
        .into_any(),
    };

    view! {
        <div class="preview-media">{media}</div>
        {move || {
            failed
                .get()
                .then(|| view! { <p class="auth-error">"Couldn't load the file."</p> })
        }}
    }
}

#[component]
pub fn LivePreview(jwt: JWT) -> impl IntoView {
    let item = RwSignal::new(None::<Item>);
    let minimized = RwSignal::new(false);
    // something arrived while minimized
    let unseen = RwSignal::new(false);
    let autoplay = RwSignal::new(LocalStorage::get(AUTOPLAY_KEY).unwrap_or(true));

    let announced = StoredValue::new(None::<(String, Medium)>);
    let seq = StoredValue::new(0_u32);
    let show = debounced(UPLOAD_DELAY, move || {
        let Some((url, medium)) = announced.get_value() else {
            return;
        };
        seq.update_value(|s| *s += 1);
        unseen.set(minimized.get_untracked());
        item.set(Some(Item {
            url,
            medium,
            seq: seq.get_value(),
        }));
    });
    notifications::listen(ENV.ws, jwt, move |message| {
        let ServerMessage::NewFile { medium, public_url } = message;
        // a first frame uploaded from this page is not a result
        if is_output(&public_url) {
            announced.set_value(Some((public_url, medium)));
            show();
        }
    });

    let toggle_autoplay = move |_| {
        let on = !autoplay.get_untracked();
        autoplay.set(on);
        // only a preference: nothing to do if it can't be stored
        let _ = LocalStorage::set(AUTOPLAY_KEY, on);
    };
    let toggle_minimized = move |_| {
        minimized.update(|m| *m = !*m);
        unseen.set(false);
    };

    view! {
        <Show when=move || item.with(Option::is_some)>
            <aside class="preview" class:minimized=move || minimized.get()>
                <header class="preview-bar">
                    <button
                        type="button"
                        class="preview-title"
                        title="Minimize or restore"
                        on:click=toggle_minimized
                    >
                        {move || if minimized.get() { "▴ " } else { "▾ " }}
                        "Latest output"
                        {move || unseen.get().then(|| view! { <span class="preview-new">"new"</span> })}
                    </button>
                    <button
                        type="button"
                        class="preview-btn"
                        aria-pressed=move || autoplay.get().to_string()
                        on:click=toggle_autoplay
                    >
                        {move || if autoplay.get() { "Autoplay on" } else { "Autoplay off" }}
                    </button>
                    <button
                        type="button"
                        class="preview-btn"
                        title="Close until the next file"
                        on:click=move |_| item.set(None)
                    >
                        "✕"
                    </button>
                </header>
                // removed while minimized, so nothing plays unseen
                {move || {
                    (!minimized.get())
                        .then(|| item.get())
                        .flatten()
                        .map(|item| view! { <Media item autoplay /> })
                }}
            </aside>
        </Show>
    }
}

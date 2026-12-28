//! A small version of the Outputs page, floating at the bottom right: today's videos,
//! jumping to each new one the server announces. It can be
//! minimized or closed, and takes no keys from the page around it.

use std::time::Duration;

use chrono::NaiveDate;
use domain::storyboard::{draft::DraftID, inference::Medium};
use dto::resources::{uploads::UploadedFile, ws::ServerMessage};
use gloo_storage::{LocalStorage, Storage};
use leptos::prelude::*;
use pkg::{auth::claims::JWT, types::strings::URL};
use wasm_bindgen_futures::{spawn_local, JsFuture};

use crate::stored::use_stored;
use crate::{
    api::upload::UploadApi,
    components::connection_light::ConnectionLight,
    debounce::debounced,
    env::ENV,
    media::{file_name, is_output, is_video},
    notifications::{self, Status},
};

/// A file is announced when its upload starts, not once it's there.
const UPLOAD_DELAY: Duration = Duration::from_secs(2);
/// A large file may take longer than that: how often it is looked for again.
const RETRIES: u32 = 5;
const AUTOPLAY_KEY: &str = "plap.preview.autoplay";

/// The day the server stores uploads under right now, which is the UTC one.
fn today() -> Option<NaiveDate> {
    let now = String::from(js_sys::Date::new_0().to_iso_string());
    now.get(..10)?.parse().ok()
}

/// Where the announced file is in `files`.
fn position_of(files: &[UploadedFile], public_url: &str) -> Option<usize> {
    files
        .iter()
        .position(|file| public_url.ends_with(&file.path.0))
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
fn Media(file: UploadedFile, autoplay: RwSignal<bool>) -> impl IntoView {
    let video = NodeRef::<leptos::html::Video>::new();
    // switching autoplay on starts the video on show
    Effect::new(move |_| {
        if let (true, Some(video)) = (autoplay.get(), video.get()) {
            play(video);
        }
    });

    if is_video(&file.path.0) {
        view! {
            <video
                node_ref=video
                src=file.url
                controls=true
                loop=true
                playsinline=true
                preload="auto"
                on:loadeddata=move |_| {
                    if let (true, Some(video)) = (autoplay.get_untracked(), video.get_untracked()) {
                        play(video);
                    }
                }
            ></video>
        }
        .into_any()
    } else {
        let name = file_name(&file.path.0).to_string();
        view! { <img src=file.url alt=name /> }.into_any()
    }
}

#[component]
pub fn LivePreview(
    jwt: JWT,
    /// told about each result made from a draft: its id and where it is
    #[prop(optional)]
    on_draft: Option<Callback<(DraftID, String)>>,
) -> impl IntoView {
    let api = StoredValue::new(UploadApi::new(jwt.clone(), URL(ENV.api_local.into())));
    let files = RwSignal::new(Vec::<UploadedFile>::new());
    let index = RwSignal::new(0_usize);
    let error = RwSignal::new(None::<String>);
    let minimized = RwSignal::new(false);
    let closed = RwSignal::new(false);
    // something arrived while minimized
    let unseen = RwSignal::new(false);
    // counts the announcements, so that each one loads afresh, from the start
    let arrivals = RwSignal::new(0_u32);
    // switched in one tab, switched in all of them
    let autoplay = use_stored(AUTOPLAY_KEY, || {
        LocalStorage::get(AUTOPLAY_KEY).unwrap_or(true)
    });

    // the public url of an announced file that isn't listed yet
    let awaited = StoredValue::new(None::<String>);
    let tries = StoredValue::new(0_u32);
    // replies to anything but the latest request are dropped
    let latest = StoredValue::new(0_u32);

    let fetch = move || {
        let Some(date) = today() else { return };
        latest.update_value(|id| *id += 1);
        let id = latest.get_value();
        spawn_local(async move {
            let reply = api.get_value().list(date, Medium::Video).await;
            if latest.try_get_value() != Some(id) {
                return;
            }
            let listed = match reply {
                Ok(listed) => listed,
                Err(e) => {
                    error.set(Some(format!("Failed to list today's files: {e}")));
                    return;
                }
            };
            error.set(None);
            let generated: Vec<UploadedFile> = listed
                .into_iter()
                .filter(|f| is_output(&f.path.0))
                .collect();
            let newest = generated.len().saturating_sub(1);
            let found = awaited
                .get_value()
                .and_then(|url| position_of(&generated, &url));
            // on the first fetch, and when the day has turned, show the newest
            let showing = files.with_untracked(|f| f.get(index.get_untracked()).cloned());
            let was_newest = index.get_untracked() + 1 >= files.with_untracked(Vec::len);
            let stay = showing
                .filter(|_| !was_newest)
                .and_then(|s| generated.iter().position(|f| f.path == s.path));
            files.set(generated);
            index.set(found.or(stay).unwrap_or(newest));
            if found.is_some() {
                awaited.set_value(None);
                arrivals.update(|a| *a += 1);
                unseen.set(minimized.get_untracked());
                closed.set(false);
            }
        });
    };
    fetch();

    let look = debounced(UPLOAD_DELAY, fetch);
    // looks again while the announced file still isn't there
    Effect::new(move |_| {
        files.track();
        if awaited.get_value().is_some() && tries.get_value() < RETRIES {
            tries.update_value(|t| *t += 1);
            look();
        }
    });
    let connection = notifications::listen(ENV.ws, jwt, move |message| {
        let ServerMessage::NewFile {
            public_url,
            draft_id,
            ..
        } = message
        else {
            return;
        };
        // a first frame uploaded from this page is not a result
        if is_output(&public_url) {
            if let (Some(id), Some(on_draft)) = (draft_id, on_draft) {
                on_draft.run((id, public_url.clone()));
            }
            // the panel follows videos; an image only reaches the draft it came from
            if is_video(&public_url) {
                awaited.set_value(Some(public_url));
                tries.set_value(0);
                look();
            }
        }
    });
    // whatever was announced while disconnected was missed
    Effect::new(move |opened: Option<bool>| {
        let open = connection.is_some_and(|c| c.status.get() == Status::Open);
        let before = opened.unwrap_or(false);
        // the first connection comes with the first fetch
        if open && before {
            fetch();
        }
        before || open
    });

    let count = move || files.with(Vec::len);
    // computed here: a `>` inside the view's attributes would end the tag early
    let at_last = move || index.get() + 1 >= count();
    let current = move || files.with(|f| f.get(index.get()).cloned());
    let go = move |to: usize| index.set(to.min(count().saturating_sub(1)));
    // changes only when another file is to be shown, so that fetching the list
    // again doesn't restart a playing video
    let shown = Memo::new(move |_| (current().map(|f| f.path.0), arrivals.get()));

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
    let visible = move || !closed.get() && (count() != 0 || error.with(Option::is_some));

    view! {
        {connection
            .map(|connection| {
                view! {
                    <Show when=move || !visible()>
                        <div class="conn-floating">
                            <ConnectionLight connection />
                        </div>
                    </Show>
                }
            })}
        <Show when=visible>
            <aside class="preview" class:minimized=move || minimized.get()>
                <header class="preview-bar">
                    {connection.map(|connection| view! { <ConnectionLight connection /> })}
                    <button
                        type="button"
                        class="preview-title"
                        title="Minimize or restore"
                        on:click=toggle_minimized
                    >
                        {move || if minimized.get() { "▴ " } else { "▾ " }}
                        "Today's outputs"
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
                        on:click=move |_| closed.set(true)
                    >
                        "✕"
                    </button>
                </header>
                // removed while minimized, so nothing plays unseen
                <Show when=move || !minimized.get()>
                    {move || error.get().map(|e| view! { <p class="auth-error">{e}</p> })}
                    {move || {
                        current()
                            .map(|file| {
                                let name = file_name(&file.path.0).to_string();
                                view! {
                                    <div class="preview-file">
                                        <span>{format!("{} / {}", index.get() + 1, count())}</span>
                                        // the tooltip has the whole name when it is cut short
                                        <span class="preview-name" title=name.clone()>
                                            {name.clone()}
                                        </span>
                                        <a
                                            class="link-btn"
                                            href=file.url
                                            target="_blank"
                                            rel="noopener"
                                        >
                                            "Open original"
                                        </a>
                                    </div>
                                }
                            })
                    }}
                    <div class="preview-media">
                        // keyed, so each file gets an element of its own
                        <For
                            each=move || {
                                let key = shown.get();
                                files
                                    .with_untracked(|f| f.get(index.get_untracked()).cloned())
                                    .map(|file| (key, file))
                            }
                            key=|(key, _)| key.clone()
                            children=move |(_, file)| view! { <Media file autoplay /> }
                        />
                    </div>
                    <div class="preview-nav">
                        <button
                            type="button"
                            class="preview-btn"
                            title="Previous"
                            disabled=move || index.get() == 0
                            on:click=move |_| go(index.get_untracked().saturating_sub(1))
                        >
                            "‹"
                        </button>
                        <input
                            class="out-slider"
                            type="range"
                            min="0"
                            max=move || count().saturating_sub(1).to_string()
                            prop:value=move || index.get().to_string()
                            on:input=move |ev| {
                                if let Ok(to) = event_target_value(&ev).parse::<usize>() {
                                    go(to);
                                }
                            }
                        />
                        <button
                            type="button"
                            class="preview-btn"
                            title="Next"
                            disabled=at_last
                            on:click=move |_| go(index.get_untracked() + 1)
                        >
                            "›"
                        </button>
                    </div>
                </Show>
            </aside>
        </Show>
    }
}

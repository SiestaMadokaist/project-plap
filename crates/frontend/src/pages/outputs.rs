//! What the user has generated: pick a day, then go through its files one by one.

use std::time::Duration;

use chrono::NaiveDate;
use domain::{storage::StoragePath, storyboard::inference::Medium};
use dto::resources::{uploads::UploadedFile, ws::ServerMessage};
use leptos::prelude::*;
use pkg::{auth::claims::JWT, types::strings::URL};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlElement;

use crate::{
    api::upload::UploadApi,
    components::{
        connection_light::ConnectionLight, dash_bar::DashBar, page_title::use_page_title,
        thumbnail_strip::ThumbnailStrip,
    },
    debounce::debounced,
    env::ENV,
    media::{file_name, is_output, is_video},
    notifications::{self, Status},
};

/// How long after a file is announced before the list is fetched again: it is
/// announced when its upload starts, not once it's there.
const UPLOAD_DELAY: Duration = Duration::from_secs(2);

/// The file that was on show before the list was fetched again.
struct Previous {
    path: StoragePath,
    /// whether it was the newest, in which case a newer one is followed
    was_last: bool,
}

/// The position to show once the list is `files`: the same file as before if
/// it's still there, the newest one otherwise.
fn landing(previous: Option<&Previous>, files: &[UploadedFile]) -> usize {
    let last = files.len().saturating_sub(1);
    match previous {
        Some(p) if !p.was_last => files.iter().position(|f| f.path == p.path).unwrap_or(last),
        _ => last,
    }
}

/// The medium a value of the images/videos dropdown stands for.
fn medium_of(value: &str) -> Medium {
    if value == "image" {
        Medium::Image
    } else {
        Medium::Video
    }
}

/// Whether the keyboard focus is somewhere that uses the arrow keys itself.
fn typing(ev: &leptos::ev::KeyboardEvent) -> bool {
    let tag = ev
        .target()
        .and_then(|target| target.dyn_into::<HtmlElement>().ok())
        .map(|element| element.tag_name());
    matches!(tag.as_deref(), Some("INPUT" | "SELECT" | "TEXTAREA"))
}

/// Takes the focus off the dropdown that raised `ev`: a focused one would use
/// the arrow keys itself.
fn release_dropdown(ev: &leptos::ev::Event) {
    if let Some(select) = ev.target().and_then(|t| t.dyn_into::<HtmlElement>().ok()) {
        // fails for nothing that has focus
        let _ = select.blur();
    }
}

#[component]
pub fn Outputs(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    use_page_title(|| "Outputs · Project-Plap".to_string());

    let api = StoredValue::new(UploadApi::new(jwt.clone(), URL(ENV.api_local.into())));
    let dates = RwSignal::new(Vec::<NaiveDate>::new());
    let selected = RwSignal::new(None::<NaiveDate>);
    let medium = RwSignal::new(Medium::Video);
    let files = RwSignal::new(Vec::<UploadedFile>::new());
    let index = RwSignal::new(0usize);
    let loading = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // counts the requests, so that a slow reply to an earlier one is dropped
    let latest = StoredValue::new(0u32);

    let next_request = move || {
        let id = latest.get_value().wrapping_add(1);
        latest.set_value(id);
        id
    };
    let is_latest = move |id: u32| latest.try_get_value() == Some(id);

    // Shows `date`. Starts from its newest file, or, given what was on show
    // before, stays on that file.
    let load_files = move |date: NaiveDate, previous: Option<Previous>| {
        let id = next_request();
        selected.set(Some(date));
        loading.set(true);
        error.set(None);
        let shown = medium.get_untracked();
        spawn_local(async move {
            let reply = api.get_value().list(date, shown).await;
            if !is_latest(id) {
                return;
            }
            match reply {
                Ok(listed) => {
                    let generated: Vec<UploadedFile> = listed
                        .into_iter()
                        .filter(|f| is_output(&f.path.0))
                        .collect();
                    index.try_set(landing(previous.as_ref(), &generated));
                    files.try_set(generated);
                }
                Err(e) => {
                    files.try_set(Vec::new());
                    error.try_set(Some(format!("Failed to list {date}: {e}")));
                }
            }
            loading.try_set(false);
        });
    };

    // Fetches the days, and shows the one that was open (or the newest). With
    // `stay`, the file on show stays on show.
    let load_dates = move |stay: bool| {
        let previous = if stay {
            files.with_untracked(|f| {
                let at = index.get_untracked();
                f.get(at).map(|file| Previous {
                    path: file.path.clone(),
                    was_last: at + 1 >= f.len(),
                })
            })
        } else {
            None
        };
        // watching the newest file of the newest day: a file on a new day is
        // followed there
        let follow = stay
            && selected.get_untracked() == dates.with_untracked(|d| d.first().copied())
            && previous.as_ref().is_none_or(|p| p.was_last);
        let id = next_request();
        loading.set(true);
        error.set(None);
        spawn_local(async move {
            let reply = api.get_value().dates().await;
            if !is_latest(id) {
                return;
            }
            match reply {
                Ok(listed) => {
                    let keep = selected
                        .get_untracked()
                        .filter(|date| !follow && listed.contains(date))
                        .or_else(|| listed.first().copied());
                    dates.try_set(listed);
                    match keep {
                        Some(date) => load_files(date, previous),
                        None => {
                            selected.try_set(None);
                            files.try_set(Vec::new());
                            loading.try_set(false);
                        }
                    }
                }
                Err(e) => {
                    error.try_set(Some(format!("Failed to list the days: {e}")));
                    loading.try_set(false);
                }
            }
        });
    };
    load_dates(false);

    // several files announced close together are fetched once
    let on_new_file = debounced(UPLOAD_DELAY, move || load_dates(true));
    let connection = notifications::listen(ENV.ws, jwt.clone(), move |message| {
        let ServerMessage::NewFile { public_url, .. } = message else {
            return;
        };
        // an input, such as a first frame, isn't listed here
        if is_output(&public_url) {
            on_new_file();
        }
    });
    // whatever was announced while disconnected was missed
    Effect::new(move |opened: Option<bool>| {
        let open = connection.is_some_and(|c| c.status.get() == Status::Open);
        let before = opened.unwrap_or(false);
        // the first connection comes with the first fetch
        if open && before {
            load_dates(true);
        }
        before || open
    });

    let count = move || files.with(Vec::len);
    let has_files = move || count() > 0;
    // computed here: a `>` inside the view's attributes would end the tag early
    let at_last = move || index.get() + 1 >= count();
    let current = move || files.with(|f| f.get(index.get()).cloned());
    let go = move |to: usize| {
        let last = count().saturating_sub(1);
        index.set(to.min(last));
    };

    // the video on show, when the current file is one
    let video = NodeRef::<leptos::html::Video>::new();

    // ← and → move through the files, Space plays the video and R refreshes, unless a box
    // is using the keys
    let keys = window_event_listener(leptos::ev::keydown, move |ev| {
        if typing(&ev) || ev.ctrl_key() || ev.alt_key() || ev.meta_key() {
            return;
        }
        let to = match ev.key().as_str() {
            "ArrowLeft" => index.get_untracked().saturating_sub(1),
            "ArrowRight" => index.get_untracked() + 1,
            " " => {
                // plays or pauses the video on show, if the file is one. A
                // focused video or button would otherwise act on it as well.
                if let Some(video) = video.get_untracked() {
                    ev.prevent_default();
                    if video.paused() {
                        // refused only when the browser blocks playback, and
                        // then there is nothing to do
                        let _ = video.play();
                    } else {
                        let _ = video.pause();
                    }
                }
                return;
            }
            "r" | "R" => {
                // the same as the button: fetches the days and files again
                if !loading.get_untracked() {
                    load_dates(false);
                }
                return;
            }
            _ => return,
        };
        // a focused video would otherwise also skip through itself
        ev.prevent_default();
        go(to);
    });
    on_cleanup(move || keys.remove());

    let on_date = move |ev: leptos::ev::Event| {
        if let Ok(date) = event_target_value(&ev).parse::<NaiveDate>() {
            load_files(date, None);
        }
        release_dropdown(&ev);
    };

    let on_medium = move |ev: leptos::ev::Event| {
        medium.set(medium_of(&event_target_value(&ev)));
        // the other kind's files are not left on show while these are fetched
        files.set(Vec::new());
        // with no day yet, the fetch of the days lists this kind when it arrives
        if let Some(date) = selected.get_untracked() {
            load_files(date, None);
        }
        release_dropdown(&ev);
    };

    let on_jump = move |ev: leptos::ev::Event| {
        if let Ok(to) = event_target_value(&ev).parse::<usize>() {
            go(to);
        }
        release_dropdown(&ev);
    };

    let media = move || {
        current().map(|file| {
            let name = file_name(&file.path.0).to_string();
            if is_video(&file.path.0) {
                view! { <video node_ref=video src=file.url controls=true loop=true></video> }
                    .into_any()
            } else {
                view! { <img src=file.url alt=name /> }.into_any()
            }
        })
    };

    view! {
        <main class="dash">
            <DashBar jwt set_session />

            <section class="dash-body wide">
                <h1>"Outputs"</h1>

                <div class="out-toolbar">
                    <select
                        class="panel-input tpl-select"
                        aria-label="Images or videos"
                        on:change=on_medium
                    >
                        <option value="video" prop:selected=move || medium.get() == Medium::Video>
                            "Videos"
                        </option>
                        <option value="image" prop:selected=move || medium.get() == Medium::Image>
                            "Images"
                        </option>
                    </select>
                    <select class="panel-input tpl-select" on:change=on_date>
                        <option value="" disabled=true prop:selected=move || selected.get().is_none()>
                            "— choose a day —"
                        </option>
                        <For
                            each=move || dates.get()
                            key=|date| *date
                            children=move |date| {
                                view! {
                                    <option
                                        value=date.to_string()
                                        prop:selected=move || selected.get() == Some(date)
                                    >
                                        {date.to_string()}
                                    </option>
                                }
                            }
                        />
                    </select>
                    <button
                        class="ghost-btn"
                        title="Refresh (R)"
                        disabled=move || loading.get()
                        on:click=move |_| load_dates(false)
                    >
                        {move || if loading.get() { "Loading…" } else { "Refresh" }}
                    </button>
                    {connection.map(|connection| view! { <ConnectionLight connection /> })}
                </div>

                {move || error.get().map(|e| view! { <p class="auth-error">{e}</p> })}

                {move || {
                    (!loading.get() && selected.get().is_some() && count() == 0)
                        .then(|| {
                            let kind = match medium.get() {
                                Medium::Image => "images",
                                Medium::Video => "videos",
                            };
                            view! { <p class="muted">{format!("No generated {kind} on this day.")}</p> }
                        })
                }}

                <Show when=has_files>
                    <p class="muted out-caption">
                        <select class="panel-input out-jump" aria-label="Go to file" on:change=on_jump>
                            <For
                                // newest first
                                each=move || (0..count()).rev()
                                key=|at| *at
                                children=move |at| {
                                    view! {
                                        <option
                                            value=at.to_string()
                                            prop:selected=move || index.get() == at
                                        >
                                            {format!("#{}", at + 1)}
                                        </option>
                                    }
                                }
                            />
                        </select>
                        {move || format!(" / {}", count())}
                        " · "
                        {move || current().map(|file| file_name(&file.path.0).to_string())}
                        " · "
                        {move || {
                            current()
                                .map(|file| {
                                    view! {
                                        <a class="link-btn" href=file.url target="_blank" rel="noopener">
                                            "Open original"
                                        </a>
                                    }
                                })
                        }}
                    </p>

                    <div class="out-body" class:with-strip=move || medium.get() == Medium::Image>
                        <Show when=move || medium.get() == Medium::Image>
                            <div class="out-side">
                                <ThumbnailStrip files index on_pick=Callback::new(go) />
                            </div>
                        </Show>
                        <div class="out-main">
                            <div class="out-viewer">
                                <button
                                    class="ghost-btn"
                                    title="First"
                                    disabled=move || index.get() == 0
                                    on:click=move |_| go(0)
                                >
                                    "«"
                                </button>
                                <button
                                    class="ghost-btn"
                                    title="Previous (←)"
                                    disabled=move || index.get() == 0
                                    on:click=move |_| go(index.get_untracked().saturating_sub(1))
                                >
                                    "‹"
                                </button>
                                <div class="out-stage">{media}</div>
                                <button
                                    class="ghost-btn"
                                    title="Next (→)"
                                    disabled=at_last
                                    on:click=move |_| go(index.get_untracked() + 1)
                                >
                                    "›"
                                </button>
                                <button
                                    class="ghost-btn"
                                    title="Last"
                                    disabled=at_last
                                    on:click=move |_| go(usize::MAX)
                                >
                                    "»"
                                </button>
                            </div>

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
                        </div>
                    </div>
                </Show>
            </section>
        </main>
    }
}

#[cfg(test)]
mod tests {
    use domain::storage::StoragePath;
    use dto::resources::uploads::UploadedFile;

    use super::{landing, Previous};
    use crate::media::{is_output, is_video};

    fn file(path: &str) -> UploadedFile {
        UploadedFile {
            path: StoragePath(path.to_string()),
            url: String::new(),
        }
    }

    #[test]
    fn everything_but_the_inputs_is_generated() {
        assert!(is_output("alice/2026-12-04/outputs/1-a.png"));
        assert!(is_output("alice/2026-12-04/output/1-a.png"));
        assert!(is_output("alice/2026-12-04/1-a.png"));
        assert!(!is_output("alice/2026-12-04/input/1-a.png"));
        // a file that is only called `input` isn't a folder
        assert!(is_output("alice/2026-12-04/outputs/input"));
    }

    #[test]
    fn videos_are_told_by_their_extension() {
        assert!(is_video("a/b/output/1-a.mp4"));
        assert!(is_video("a/b/output/1-a.WEBM"));
        assert!(!is_video("a/b/output/1-a.png"));
        assert!(!is_video("a/b/output/mp4"));
    }

    #[test]
    fn the_same_file_stays_on_show() {
        let files =
            |names: &[&str]| -> Vec<UploadedFile> { names.iter().map(|n| file(n)).collect() };
        let before = |path: &str, was_last| Previous {
            path: StoragePath(path.to_string()),
            was_last,
        };
        let now = files(&["u/d/a", "u/d/b", "u/d/c", "u/d/d"]);
        // a fresh list starts from the newest
        assert_eq!(landing(None, &now), 3);
        // a file in the middle stays, whatever is added after it
        assert_eq!(landing(Some(&before("u/d/b", false)), &now), 1);
        // the newest follows the newer one
        assert_eq!(landing(Some(&before("u/d/c", true)), &now), 3);
        // one that is gone goes to the newest
        assert_eq!(landing(Some(&before("u/d/x", false)), &now), 3);
        assert_eq!(landing(None, &[]), 0);
    }
}

//! The latest thing generated from a draft. It is announced while it is still
//! being uploaded, so loading it is tried again for a while.

use std::time::Duration;

use leptos::prelude::*;

use super::Doc;
use crate::media::is_video;

/// The waits between attempts to load a file, in seconds.
const WAITS: [u64; 6] = [2, 3, 5, 10, 20, 30];

/// `url` as asked for on attempt `attempt`: later ones are marked, so that a
/// cached "not found" isn't what comes back.
fn attempt_url(url: &str, attempt: u32) -> String {
    match attempt {
        0 => url.to_string(),
        n => {
            let join = if url.contains('?') { '&' } else { '?' };
            format!("{url}{join}retry={n}")
        }
    }
}

/// The preview column of scene `scene`, kept even while there is nothing in it.
#[component]
pub(super) fn DraftPreview(doc: RwSignal<Doc>, scene: usize) -> impl IntoView {
    let url = Memo::new(move |_| {
        doc.with(|d| {
            let preview = d.scene(scene)?.preview.as_ref()?;
            Some(preview.0.clone())
        })
    });

    // rebuilt for each new url, so the attempts start over
    view! {
        <div class="scene-column draft-preview">
            <span class="field-label">"Preview"</span>
            {move || match url.get() {
                Some(url) => view! { <RetryingMedia url /> }.into_any(),
                None => view! { <div class="preview-empty">"Nothing generated yet"</div> }.into_any(),
            }}
        </div>
    }
}

#[component]
fn RetryingMedia(url: String) -> impl IntoView {
    let attempt = RwSignal::new(0_u32);
    // the attempt the current round of retries started with
    let round = RwSignal::new(0_u32);
    let loaded = RwSignal::new(false);
    let gave_up = RwSignal::new(false);

    let on_error = move |_| {
        let tried = attempt.get_untracked() - round.get_untracked();
        match WAITS.get(tried as usize) {
            Some(seconds) => set_timeout(
                move || {
                    // gone if the preview was replaced meanwhile
                    attempt.try_update(|n| *n += 1);
                },
                Duration::from_secs(*seconds),
            ),
            None => gave_up.set(true),
        }
    };
    let try_again = move |_| {
        gave_up.set(false);
        round.set(attempt.get_untracked() + 1);
        attempt.update(|n| *n += 1);
    };

    let src = {
        let url = url.clone();
        move || attempt_url(&url, attempt.get())
    };
    let media = if is_video(&url) {
        view! {
            <video
                class:hidden=move || !loaded.get()
                src=src
                controls=true
                loop=true
                muted=true
                on:loadedmetadata=move |_| loaded.set(true)
                on:error=on_error
            ></video>
        }
        .into_any()
    } else {
        view! {
            <img
                class:hidden=move || !loaded.get()
                src=src
                alt="Latest result of this scene"
                on:load=move |_| loaded.set(true)
                on:error=on_error
            />
        }
        .into_any()
    };

    view! {
        <div class="preview-result">
            {media}
            {move || {
                if gave_up.get() {
                    Some(
                        view! {
                            <p class="auth-error">"The file couldn't be loaded"</p>
                            <button class="link-btn" on:click=try_again>
                                "Try again"
                            </button>
                        }
                            .into_any(),
                    )
                } else {
                    (!loaded.get())
                        .then(|| view! { <p class="muted">"Waiting for the file…"</p> }.into_any())
                }
            }}
            <a class="link-btn" href=url target="_blank" rel="noopener">
                "Open original"
            </a>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::attempt_url;

    #[test]
    fn only_later_attempts_are_marked() {
        assert_eq!(attempt_url("https://a/b.png", 0), "https://a/b.png");
        assert_eq!(attempt_url("https://a/b.png", 2), "https://a/b.png?retry=2");
        assert_eq!(attempt_url("https://a/b?x=1", 1), "https://a/b?x=1&retry=1");
    }
}

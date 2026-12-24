//! The latest thing generated from a draft. It is announced while it is still
//! being uploaded, so loading it is tried again for a while.

use std::time::Duration;

use leptos::prelude::*;

use super::{
    image::{Gallery, ImageModal, Slot},
    Doc,
};

/// What the preview shows, for screen readers.
const ALT: &str = "Latest result of this scene";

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
pub(super) fn DraftPreview(
    doc: RwSignal<Doc>,
    scene: usize,
    /// the preview can be dragged to reorder the scenes
    on_drag_start: Callback<leptos::ev::DragEvent>,
    on_drag_end: Callback<()>,
) -> impl IntoView {
    let url = Memo::new(move |_| {
        doc.with(|d| {
            let preview = d.scene(scene)?.preview.as_ref()?;
            Some(preview.0.clone())
        })
    });

    // the image on show full size. Held here, so a newer result doesn't close it
    let viewing = RwSignal::new(false);
    let gallery = StoredValue::new(Gallery::default());
    let enlarge = Callback::new(move |source| {
        gallery.set_value(doc.with_untracked(|d| d.gallery(scene, Slot::Preview, source)));
        viewing.set(true);
    });

    // rebuilt for each new url, so the attempts start over
    view! {
        <div
            class="scene-column draft-preview"
            draggable="true"
            on:dragstart=move |ev| on_drag_start.run(ev)
            on:dragend=move |_| on_drag_end.run(())
        >
            <span class="field-label">"Preview"</span>
            {move || match url.get() {
                Some(url) => view! { <RetryingImage url enlarge /> }.into_any(),
                None => view! { <div class="preview-empty">"Nothing generated yet"</div> }.into_any(),
            }}
            <Show when=move || viewing.get()>
                <ImageModal gallery=gallery.get_value() alt=ALT open=viewing />
            </Show>
        </div>
    }
}

/// The result as a small picture in the scene list. Retried like the large one,
/// without saying anything about it.
#[component]
pub(super) fn Thumb(url: String) -> impl IntoView {
    let attempt = RwSignal::new(0_u32);
    let on_error = move |_| {
        if let Some(seconds) = WAITS.get(attempt.get_untracked() as usize) {
            set_timeout(
                move || {
                    attempt.try_update(|n| *n += 1);
                },
                Duration::from_secs(*seconds),
            );
        }
    };
    view! {
        <img
            src=move || attempt_url(&url, attempt.get())
            alt=""
            draggable="false"
            on:error=on_error
        />
    }
}

#[component]
fn RetryingImage(
    url: String,
    /// asked for when the image is clicked, with the address it loaded from
    enlarge: Callback<String>,
) -> impl IntoView {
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

    let src = move || attempt_url(&url, attempt.get());
    let shown = src.clone();

    view! {
        <div class="preview-result">
            <button
                type="button"
                class="preview-open"
                class:hidden=move || !loaded.get()
                title="View full size"
                on:click=move |_| enlarge.run(shown())
            >
                <img
                    src=src
                    alt=ALT
                    on:load=move |_| loaded.set(true)
                    on:error=on_error
                />
            </button>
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

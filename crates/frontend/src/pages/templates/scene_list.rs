//! The side list of a storyline's scenes: which one is open, where each one stands,
//! and reordering them by dragging.

use domain::storyboard::{draft::Draft, inference::InferenceArgs};
use leptos::prelude::*;
use pkg::types::range::RangeSlice;

use super::{generate::Generation, preview::Thumb, Doc};

/// The scene that is open: the picked one while it is still there, else the first.
pub(super) fn open_scene(keys: &[usize], picked: Option<usize>) -> Option<usize> {
    picked
        .filter(|key| keys.contains(key))
        .or_else(|| keys.first().copied())
}

/// The scene to open when `key` is deleted: the one after it, else the one before.
pub(super) fn neighbour(keys: &[usize], key: usize) -> Option<usize> {
    let at = keys.iter().position(|k| *k == key)?;
    keys.get(at + 1)
        .or_else(|| keys.get(at.checked_sub(1)?))
        .copied()
}

/// Whether scene `number` (from 1) of `count` is in `range`. Nothing is marked when
/// the range is every scene.
pub(super) fn is_marked(range: RangeSlice, number: usize, count: usize) -> bool {
    let (from, to) = (range.from().0, range.to().0);
    let partial = usize::try_from(to - from + 1).is_ok_and(|size| size < count);
    partial && i32::try_from(number).is_ok_and(|n| from <= n && n <= to)
}

/// The prompt as it would be sent: the refinement, else the evaluated one. A scene
/// with neither shows what was typed.
fn prompt_text(draft: &Draft) -> String {
    draft
        .evaluated
        .as_ref()
        .map(|evaluated| evaluated.finalized().0.trim().to_string())
        .filter(|text| !text.is_empty())
        .or_else(|| {
            let typed = draft.raw.content.0.trim();
            (!typed.is_empty()).then(|| typed.to_string())
        })
        .unwrap_or_else(|| "Empty prompt".to_string())
}

/// How a scene is doing: what the style colours it by, and what it says.
type Status = (&'static str, &'static str);

impl Doc {
    fn status(&self, key: usize) -> Option<Status> {
        if self.errors.contains_key(&key) {
            return Some(("bad", "Needs attention"));
        }
        if self.is_uploading(key) {
            return Some(("busy", "Uploading…"));
        }
        if self.refining.contains_key(&key) {
            return Some(("busy", "Refining…"));
        }
        self.generations
            .get(&key)
            .map(|generation| match generation {
                Generation::Sending => ("busy", "Sending…"),
                Generation::Queued(_) => ("ok", "Queued"),
                Generation::Sent(_) => ("ok", "Sent"),
                Generation::Failed(_) => ("bad", "Failed to generate"),
            })
    }
}

#[component]
pub(super) fn SceneList(
    doc: RwSignal<Doc>,
    /// the scene that is open
    open: Memo<Option<usize>>,
    /// told the scene that was clicked
    on_open: Callback<usize>,
    dragging: RwSignal<Option<usize>>,
    /// the scenes the batch actions act on
    range: Signal<RangeSlice>,
) -> impl IntoView {
    view! {
        <ol class="scene-list">
            <For
                each=move || doc.with(|d| d.keys.clone())
                key=|scene| *scene
                children=move |scene| {
                    view! { <SceneItem doc scene open on_open dragging range /> }
                }
            />
        </ol>
    }
}

#[component]
fn SceneItem(
    doc: RwSignal<Doc>,
    scene: usize,
    open: Memo<Option<usize>>,
    on_open: Callback<usize>,
    dragging: RwSignal<Option<usize>>,
    range: Signal<RangeSlice>,
) -> impl IntoView {
    let number = Memo::new(move |_| doc.with(|d| d.position(scene).map(|i| i + 1)));
    let marked = move || {
        let count = doc.with(|d| d.keys.len());
        number
            .get()
            .is_some_and(|n| is_marked(range.get(), n, count))
    };
    let text =
        Memo::new(move |_| doc.with(|d| d.scene(scene).map(prompt_text).unwrap_or_default()));
    // a video is told apart by the image it starts from, a still by its result
    let thumbnail = Memo::new(move |_| {
        doc.with(|d| {
            let draft = d.scene(scene)?;
            match &draft.args {
                InferenceArgs::LTX(_) => d.first_image(scene),
                InferenceArgs::Anima(_) => draft.preview.as_ref().map(|url| url.0.clone()),
            }
        })
    });
    let status = Memo::new(move |_| doc.with(|d| d.status(scene)));

    let on_drag_start = move |ev: leptos::ev::DragEvent| {
        if let Some(transfer) = ev.data_transfer() {
            // Firefox won't start a drag without data
            let _ = transfer.set_data("text/plain", &scene.to_string());
        }
        dragging.set(Some(scene));
    };
    let on_drag_over = move |ev: leptos::ev::DragEvent| {
        if dragging.get_untracked().is_some() {
            ev.prevent_default();
        }
    };
    let on_drop = move |ev: leptos::ev::DragEvent| {
        if let Some(source) = dragging.get_untracked() {
            ev.prevent_default();
            dragging.set(None);
            doc.update(|d| d.move_to(source, scene));
        }
    };

    view! {
        <li
            draggable="true"
            class:dragging=move || dragging.get() == Some(scene)
            on:dragstart=on_drag_start
            on:dragend=move |_| dragging.set(None)
            on:dragover=on_drag_over
            on:drop=on_drop
        >
            <button
                type="button"
                class="scene-item"
                class:in-range=marked
                aria-current=move || (open.get() == Some(scene)).then_some("true")
                on:click=move |_| on_open.run(scene)
            >
                <span class="scene-thumb">
                    {move || match thumbnail.get() {
                        Some(url) => view! { <Thumb url /> }.into_any(),
                        None => view! { <span class="muted">"No image yet"</span> }.into_any(),
                    }}
                </span>
                <span class="scene-number">{move || number.get()}</span>
                {move || {
                    status
                        .get()
                        .map(|(kind, label)| {
                            view! { <span class="scene-status" data-state=kind>{label}</span> }
                        })
                }}
                <span class="scene-prompt">{move || text.get()}</span>
            </button>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::storyline::StorylineType;
    use pkg::{
        prompt::{base::Compiled, template::Template},
        types::{range::RangeSlice, unit::Index1},
    };

    use super::{super::blank_draft, is_marked, neighbour, open_scene, prompt_text};

    #[test]
    fn the_first_scene_is_open_unless_another_is_picked_and_still_there() {
        assert_eq!(open_scene(&[4, 7], None), Some(4));
        assert_eq!(open_scene(&[4, 7], Some(7)), Some(7));
        assert_eq!(open_scene(&[4, 7], Some(9)), Some(4));
        assert_eq!(open_scene(&[], Some(9)), None);
    }

    #[test]
    fn deleting_a_scene_opens_the_one_after_or_else_before() {
        assert_eq!(neighbour(&[1, 2, 3], 2), Some(3));
        assert_eq!(neighbour(&[1, 2, 3], 3), Some(2));
        assert_eq!(neighbour(&[1], 1), None);
        assert_eq!(neighbour(&[1], 5), None);
    }

    #[test]
    fn only_a_range_that_is_some_of_the_scenes_is_marked() {
        let range = |from, to| RangeSlice::new(Index1(from), Index1(to));
        assert!(is_marked(range(2, 3), 2, 4));
        assert!(!is_marked(range(2, 3), 4, 4));
        assert!(!is_marked(range(1, 4), 2, 4));
    }

    #[test]
    fn a_scene_shows_the_prompt_that_would_be_sent() {
        let mut draft = blank_draft(StorylineType::T2I);
        assert_eq!(prompt_text(&draft), "Empty prompt");
        draft.raw.content = Template("a beach".into());
        assert_eq!(prompt_text(&draft), "a beach");
        let evaluated = draft.raw.evaluated(Default::default()).expect("no params");
        draft.evaluated = Some(evaluated.refined(Compiled("a sunny beach".into())));
        assert_eq!(prompt_text(&draft), "a sunny beach");
    }
}

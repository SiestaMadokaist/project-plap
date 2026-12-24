//! A scrollable column of image thumbnails, newest at the top, loaded a batch at a time as they come into view.

use std::{collections::HashSet, ops::Range, time::Duration};

use domain::storage::StoragePath;
use dto::resources::uploads::UploadedFile;
use leptos::{html, prelude::*};

use crate::{debounce::debounced, env::ENV, media::file_name};

/// How many load at once when the build doesn't say.
const DEFAULT_BATCH: usize = 10;

/// How long scrolling has to pause before what came into view is loaded, so that
/// a long jump doesn't load everything it passes.
const SCROLL_DELAY: Duration = Duration::from_millis(150);

fn batch_size(raw: &str) -> usize {
    raw.trim()
        .parse()
        .ok()
        .filter(|size| *size > 0)
        .unwrap_or(DEFAULT_BATCH)
}

/// The tiles in view, of `count` equal ones filling `scroll_height`, counted from the
/// top, both ends included. `None` when there is nothing to see, or it isn't laid out yet.
fn visible(top: i32, height: i32, scroll_height: i32, count: usize) -> Option<(usize, usize)> {
    if count == 0 || height <= 0 || scroll_height <= 0 {
        return None;
    }
    let pitch = f64::from(scroll_height) / count as f64;
    // float to int saturates, and a negative position becomes 0
    let at = |y: i32| ((f64::from(y) / pitch) as usize).min(count - 1);
    Some((at(top), at(top.saturating_add(height))))
}

/// Turns a file's position (oldest first) into its tile's (newest at the top), and back.
fn flipped(at: usize, count: usize) -> usize {
    count.saturating_sub(at.saturating_add(1))
}

/// The whole batches holding `first..=last`. Batches are counted from the newest
/// (last) file, which is at the top of the strip.
fn batches(first: usize, last: usize, count: usize, batch: usize) -> Range<usize> {
    let from_end = |at: usize| count.saturating_sub(at + 1) / batch;
    let start = count.saturating_sub((from_end(first) + 1).saturating_mul(batch));
    let end = count.saturating_sub(from_end(last).saturating_mul(batch));
    start..end
}

/// The scroll position that puts tile `at`, counted from the top, in the middle.
fn centered(at: usize, height: i32, scroll_height: i32, count: usize) -> i32 {
    if count == 0 {
        return 0;
    }
    let pitch = f64::from(scroll_height) / count as f64;
    let top = (at as f64 + 0.5) * pitch - f64::from(height) / 2.0;
    (top as i32).clamp(0, (scroll_height - height).max(0))
}

/// Thumbnails of `files`, the one at `index` marked and kept in the middle.
#[component]
pub fn ThumbnailStrip(
    files: RwSignal<Vec<UploadedFile>>,
    index: RwSignal<usize>,
    on_pick: Callback<usize>,
) -> impl IntoView {
    let batch = batch_size(ENV.thumb_batch);
    let strip = NodeRef::<html::Div>::new();
    // by path, so what was loaded stays loaded when the list is fetched again
    let loaded = RwSignal::new(HashSet::<StoragePath>::new());
    // off for the first placement, which would otherwise sweep from the newest
    let smooth = RwSignal::new(false);

    let load = move |top: i32, height: i32, scroll_height: i32| {
        files.with_untracked(|files| {
            let Some((upper, lower)) = visible(top, height, scroll_height, files.len()) else {
                return;
            };
            // the lowest tile in view is the oldest
            let (first, last) = (flipped(lower, files.len()), flipped(upper, files.len()));
            let new: Vec<StoragePath> = loaded.with_untracked(|loaded| {
                files
                    .get(batches(first, last, files.len(), batch))
                    .unwrap_or_default()
                    .iter()
                    .filter(|f| !loaded.contains(&f.path))
                    .map(|f| f.path.clone())
                    .collect()
            });
            if !new.is_empty() {
                loaded.update(|loaded| loaded.extend(new));
            }
        });
    };

    let on_scroll_settled = debounced(SCROLL_DELAY, move || {
        if let Some(el) = strip.get_untracked() {
            load(el.scroll_top(), el.client_height(), el.scroll_height());
        }
    });

    let current = Memo::new(move |_| {
        let at = index.get();
        files.with(|f| f.get(at).map(|file| file.path.clone()))
    });
    let count = Memo::new(move |_| files.with(Vec::len));
    // moves to the file on show when it changes, and not for a newer file that
    // arrives meanwhile, which would take the strip away from where it was scrolled
    // (it goes in at the top: the browser's scroll anchoring holds the view still)
    Effect::new(move |before: Option<Option<StoragePath>>| {
        let path = current.get();
        count.track();
        let moved = before.is_none_or(|before| before != path);
        // a frame later the tiles are laid out and can be measured
        request_animation_frame(move || {
            let Some(el) = strip.try_get_untracked().flatten() else {
                return;
            };
            let (height, scroll_height) = (el.client_height(), el.scroll_height());
            let (Some(at), Some(count)) = (index.try_get_untracked(), count.try_get_untracked())
            else {
                return;
            };
            let top = if moved {
                let top = centered(flipped(at, count), height, scroll_height, count);
                el.set_scroll_top(top);
                smooth.set(true);
                top
            } else {
                el.scroll_top()
            };
            load(top, height, scroll_height);
        });
        path
    });

    // built here: a `>` inside the view's attributes would end the tag early
    let newest_first = move || files.get().into_iter().rev().collect::<Vec<_>>();

    view! {
        <div
            node_ref=strip
            class="thumb-strip"
            class:smooth=move || smooth.get()
            on:scroll=move |_| on_scroll_settled()
        >
            <For
                each=newest_first
                key=|file| file.path.clone()
                children=move |file| {
                    let path = StoredValue::new(file.path);
                    let url = StoredValue::new(file.url);
                    let name = path.with_value(|p| file_name(&p.0).to_string());
                    let position = move || {
                        path.with_value(|p| files.with(|f| f.iter().position(|x| &x.path == p)))
                    };
                    let is_loaded = Memo::new(move |_| {
                        path.with_value(|p| loaded.with(|l| l.contains(p)))
                    });
                    view! {
                        <button
                            class="thumb"
                            class:selected=move || position() == Some(index.get())
                            title=name.clone()
                            aria-label=name
                            on:click=move |_| {
                                if let Some(at) = position() {
                                    on_pick.run(at);
                                }
                            }
                        >
                            {move || {
                                is_loaded
                                    .get()
                                    .then(|| view! { <img src=url.get_value() alt="" /> })
                            }}
                        </button>
                    }
                }
            />
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{batch_size, batches, centered, flipped, visible};

    #[test]
    fn a_batch_size_that_is_no_use_is_the_default() {
        assert_eq!(batch_size("25"), 25);
        assert_eq!(batch_size(" 4 "), 4);
        assert_eq!(batch_size("0"), 10);
        assert_eq!(batch_size("-1"), 10);
        assert_eq!(batch_size(""), 10);
    }

    #[test]
    fn the_tiles_in_view() {
        // 100 tiles of 96, seen through 480
        assert_eq!(visible(0, 480, 9600, 100), Some((0, 5)));
        assert_eq!(visible(9120, 480, 9600, 100), Some((95, 99)));
        // too few to fill the strip: all of them are in view
        assert_eq!(visible(0, 1000, 1000, 3), Some((0, 2)));
        assert_eq!(visible(0, 0, 0, 3), None);
        assert_eq!(visible(0, 480, 480, 0), None);
    }

    #[test]
    fn the_newest_is_the_top_tile() {
        assert_eq!(flipped(99, 100), 0);
        assert_eq!(flipped(0, 100), 99);
        assert_eq!(flipped(flipped(42, 100), 100), 42);
        assert_eq!(flipped(0, 0), 0);
    }

    #[test]
    fn whole_batches_are_counted_from_the_newest() {
        assert_eq!(batches(95, 99, 100, 10), 90..100);
        assert_eq!(batches(88, 93, 100, 10), 80..100);
        // the oldest batch is what is left over
        assert_eq!(batches(0, 2, 25, 10), 0..5);
        assert_eq!(batches(0, 2, 3, 10), 0..3);
    }

    #[test]
    fn the_picked_tile_goes_to_the_middle() {
        assert_eq!(centered(50, 480, 9600, 100), 4608);
        // the ends can't be centred
        assert_eq!(centered(0, 480, 9600, 100), 0);
        assert_eq!(centered(99, 480, 9600, 100), 9120);
        assert_eq!(centered(1, 1000, 1000, 3), 0);
    }
}

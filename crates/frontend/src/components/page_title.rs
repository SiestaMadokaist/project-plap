use leptos::prelude::*;

/// Keeps the browser tab's title in step with `title`, which may read signals.
/// Call it from a page, so that every page names itself in the tab.
pub fn use_page_title(title: impl Fn() -> String + 'static) {
    Effect::new(move |_| document().set_title(&title()));
}

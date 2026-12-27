use gloo_storage::{LocalStorage, Storage};
use leptos::prelude::*;
use leptos_router::hooks::use_location;
use pkg::auth::claims::JWT;

use super::account::Account;

/// Where it is kept whether the sidebar is collapsed: each page mounts its own bar.
const COLLAPSED_KEY: &str = "plap.sidebar.collapsed";

/// Whether `path` is the page at `href`, or one under it.
fn is_current(path: &str, href: &str) -> bool {
    path.strip_prefix(href)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The sidebar of every page (a top bar on a narrow screen): where to go, and who is signed in.
/// `may_leave` is asked before a link takes the user off the page.
#[component]
pub fn DashBar(
    jwt: JWT,
    set_session: WriteSignal<Option<JWT>>,
    #[prop(optional)] may_leave: Option<Callback<(), bool>>,
) -> impl IntoView {
    // the router leaves a click alone once its default is prevented
    let guard = move |ev: leptos::ev::MouseEvent| {
        // a modified click opens a new tab or window, and leaves this one be
        let leaves =
            ev.button() == 0 && !(ev.ctrl_key() || ev.meta_key() || ev.shift_key() || ev.alt_key());
        if leaves && may_leave.is_some_and(|ask| !ask.run(())) {
            ev.prevent_default();
        }
    };

    // nothing kept, or no storage, is expanded
    let collapsed = RwSignal::new(LocalStorage::get(COLLAPSED_KEY).unwrap_or(false));
    let toggle = move |_| {
        collapsed.update(|c| *c = !*c);
        // only a preference: if it can't be kept, the next page is expanded
        let _ = LocalStorage::set(COLLAPSED_KEY, collapsed.get_untracked());
    };
    let toggle_label = move || {
        if collapsed.get() {
            "Expand the sidebar"
        } else {
            "Collapse the sidebar"
        }
    };

    let path = use_location().pathname;
    // marks the link of the page being shown
    let current =
        move |href: &'static str| move || path.with(|p| is_current(p, href)).then_some("page");

    view! {
        <header class="dash-bar" data-collapsed=move || collapsed.get().to_string()>
            <span class="brand">
                <span class="brand-mark">"⬡"</span>
                <span class="brand-name">"Project-Plap"</span>
            </span>
            <button
                class="peek-btn sidebar-toggle"
                title=toggle_label
                aria-label=toggle_label
                aria-expanded=move || (!collapsed.get()).to_string()
                on:click=toggle
            >
                {move || if collapsed.get() { "»" } else { "«" }}
            </button>
            <nav class="dash-nav">
                <a class="nav-link" title="Controls" href="/hq/controls" aria-current=current("/hq/controls") on:click=guard>
                    <span class="nav-icon" aria-hidden="true">"⚙️"</span>
                    <span class="nav-label">"Controls"</span>
                </a>
                <a class="nav-link" title="Models" href="/hq/models" aria-current=current("/hq/models") on:click=guard>
                    <span class="nav-icon" aria-hidden="true">"📦"</span>
                    <span class="nav-label">"Models"</span>
                </a>
                <a class="nav-link" title="Storyboard" href="/hq/templates" aria-current=current("/hq/templates")>
                    <span class="nav-icon" aria-hidden="true">"🎬"</span>
                    <span class="nav-label">"Storyboard"</span>
                </a>
                <a class="nav-link" title="Ollama" href="/hq/ollama" aria-current=current("/hq/ollama") on:click=guard>
                    <span class="nav-icon" aria-hidden="true">"🦙"</span>
                    <span class="nav-label">"Ollama"</span>
                </a>
                <a class="nav-link" title="Outputs" href="/hq/outputs" aria-current=current("/hq/outputs") on:click=guard>
                    <span class="nav-icon" aria-hidden="true">"🖼"</span>
                    <span class="nav-label">"Outputs"</span>
                </a>
            </nav>
            <Account jwt set_session />
        </header>
    }
}

#[cfg(test)]
mod tests {
    use super::is_current;

    #[test]
    fn a_page_and_those_under_it_are_current() {
        assert!(is_current("/hq/models", "/hq/models"));
        assert!(is_current("/hq/models/x", "/hq/models"));
        assert!(!is_current("/hq/models-old", "/hq/models"));
        assert!(!is_current("/hq/outputs", "/hq/models"));
    }
}

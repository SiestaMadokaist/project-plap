use leptos::prelude::*;
use pkg::auth::claims::JWT;

use super::account::Account;

/// The bar at the top of every page: where to go, and who is signed in.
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

    view! {
        <header class="dash-bar">
            <span class="brand">
                <span class="brand-mark">"⬡"</span>
                <span class="brand-name">"Project-Plap"</span>
            </span>
            <nav class="dash-nav">
                <a class="ghost-btn" href="/hq/controls" on:click=guard>
                    "Controls"
                </a>
                <a class="ghost-btn" href="/hq/models" on:click=guard>
                    "Models"
                </a>
                <a class="ghost-btn" href="/hq/templates">
                    "Storyboard"
                </a>
                <a class="ghost-btn" href="/hq/outputs" on:click=guard>
                    "Outputs"
                </a>
                <a class="ghost-btn" href="/hq/ollama" on:click=guard>
                    "Ollama"
                </a>
            </nav>
            <Account jwt set_session />
        </header>
    }
}

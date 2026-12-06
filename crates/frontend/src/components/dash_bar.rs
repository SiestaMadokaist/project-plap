use leptos::prelude::*;
use pkg::auth::claims::JWT;

use super::account::Account;

/// The bar at the top of every page: where to go, and who is signed in.
#[component]
pub fn DashBar(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    view! {
        <header class="dash-bar">
            <span class="brand">
                <span class="brand-mark">"⬡"</span>
                <span class="brand-name">"Project-Plap"</span>
            </span>
            <nav class="dash-nav">
                <a class="ghost-btn" href="/hq/controls">
                    "Controls"
                </a>
                <a class="ghost-btn" href="/hq/templates">
                    "Storyboard"
                </a>
                <a class="ghost-btn" href="/hq/outputs">
                    "Outputs"
                </a>
            </nav>
            <Account jwt set_session />
        </header>
    }
}

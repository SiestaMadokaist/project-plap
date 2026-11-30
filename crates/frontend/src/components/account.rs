use leptos::prelude::*;
use pkg::auth::claims::JWT;

use crate::session;

/// Who is signed in, beside the button that signs them out.
#[component]
pub fn Account(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    let user = session::claims(&jwt).map(|claims| {
        view! {
            <span class="account-name" title=claims.sub>
                {claims.username.to_string()}
            </span>
        }
    });

    let logout = move |_| {
        session::clear();
        set_session.set(None);
    };

    view! {
        <div class="account">
            {user}
            <button class="ghost-btn" on:click=logout>
                "Log out"
            </button>
        </div>
    }
}

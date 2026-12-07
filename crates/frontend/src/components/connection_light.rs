//! A dot showing whether the server can reach this page: green when connected,
//! gray while connecting, red when not. Clicking it connects again.

use leptos::prelude::*;

use crate::notifications::{Connection, Status};

#[component]
pub fn ConnectionLight(connection: Connection) -> impl IntoView {
    let status = connection.status;
    let state = move || match status.get() {
        Status::Connecting => "connecting",
        Status::Open => "open",
        Status::Closed => "closed",
    };
    let label = move || match status.get() {
        Status::Connecting => "Connecting…",
        Status::Open => "Live. Click to reconnect",
        Status::Closed => "Disconnected. Click to reconnect",
    };

    view! {
        <button
            type="button"
            class="conn-light"
            data-state=state
            title=label
            aria-label=label
            on:click=move |_| connection.reconnect()
        ></button>
    }
}

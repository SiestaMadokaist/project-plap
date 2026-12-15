//! A dot showing whether the server can reach this page: green when connected,
//! gray while connecting, red when not (a ring when switched off). Clicking it
//! switches the connection off, or back on.

use leptos::prelude::*;

use crate::notifications::{Connection, Status};

#[component]
pub fn ConnectionLight(connection: Connection) -> impl IntoView {
    let status = connection.status;
    let state = move || match status.get() {
        Status::Connecting => "connecting",
        Status::Open => "open",
        Status::Closed => "closed",
        Status::Off => "off",
    };
    let label = move || match status.get() {
        Status::Connecting => "Connecting… Click to cancel",
        Status::Open => "Live. Click to disconnect",
        Status::Closed => "Connection lost, trying again. Click to connect now",
        Status::Off => "Disconnected. Click to connect",
    };

    view! {
        <button
            type="button"
            class="conn-light"
            data-state=state
            title=label
            aria-label=label
            on:click=move |_| connection.toggle()
        ></button>
    }
}

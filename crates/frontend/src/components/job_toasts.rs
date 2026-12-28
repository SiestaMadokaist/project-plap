//! What failed in the queue, said over whatever page is open.

use dto::resources::ws::ServerMessage;
use leptos::prelude::*;
use pkg::auth::claims::JWT;

use crate::{env::ENV, notifications};

/// the most that are on screen: the oldest makes way
const MAX_SHOWN: usize = 5;

fn text(action_id: &str, error: &str) -> String {
    format!("inference - {action_id} - failed because {error}")
}

/// Listens for the whole signed-in app. A toast stays until it is closed: the failure may come
/// while nobody is looking.
#[component]
pub fn JobToasts(jwt: JWT) -> impl IntoView {
    let toasts = RwSignal::new(Vec::<(u32, String)>::new());
    let next = StoredValue::new(0_u32);
    notifications::listen(ENV.ws, jwt, move |message| {
        let ServerMessage::JobFailed {
            action_id, error, ..
        } = message
        else {
            return;
        };
        next.update_value(|n| *n += 1);
        let toast = (next.get_value(), text(&action_id.0, &error));
        toasts.update(|shown| {
            shown.push(toast);
            if shown.len() > MAX_SHOWN {
                shown.remove(0);
            }
        });
    });

    view! {
        <div class="toasts" role="alert">
            <For each=move || toasts.get() key=|(id, _)| *id let:toast>
                <div class="toast">
                    <span>{toast.1}</span>
                    <button
                        type="button"
                        class="peek-btn"
                        aria-label="Close"
                        on:click=move |_| toasts.update(|t| t.retain(|(id, _)| *id != toast.0))
                    >
                        "×"
                    </button>
                </div>
            </For>
        </div>
    }
}

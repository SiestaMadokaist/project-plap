//! What the server pushes over its websocket, such as a file being uploaded into
//! the user's folder.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use dto::resources::ws::{ServerMessage, WS_PROTOCOL};
use futures_util::StreamExt;
use gloo_net::websocket::{futures::WebSocket, Message};
use leptos::prelude::*;
use pkg::auth::claims::JWT;
use wasm_bindgen_futures::{spawn_local, JsFuture};

/// The first wait before connecting again after the connection was lost.
const RECONNECT_MS: i32 = 5_000;
/// The longest wait: every attempt, refused ones too, runs the server's lambda.
const MAX_RECONNECT_MS: i32 = 5 * 60_000;
/// A connection that lasted this long was a working one.
const STABLE_MS: f64 = 60_000.0;

/// How long to wait before the next attempt, after a connection that lasted
/// `lasted_ms` and was waited `previous` for.
fn next_wait(previous: i32, lasted_ms: f64) -> i32 {
    if lasted_ms >= STABLE_MS {
        RECONNECT_MS
    } else {
        previous.saturating_mul(2).min(MAX_RECONNECT_MS)
    }
}

async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        // fails only without a window, which a page always has
        let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    // a timer doesn't reject
    let _ = JsFuture::from(promise).await;
}

/// Connects to `url` as the owner of `jwt` and passes on every message. Connects
/// again when the connection is lost (the server ends it after a while), and
/// stops when the calling component is unmounted. Does nothing if `url` is empty.
pub fn listen(url: &'static str, jwt: JWT, on_message: impl Fn(ServerMessage) + 'static) {
    if url.is_empty() {
        return;
    }
    let closed = Arc::new(AtomicBool::new(false));
    on_cleanup({
        let closed = closed.clone();
        move || closed.store(true, Ordering::Relaxed)
    });

    spawn_local(async move {
        let mut wait = RECONNECT_MS;
        while !closed.load(Ordering::Relaxed) {
            let opened_at = js_sys::Date::now();
            // browsers can't set headers on a websocket, so the token goes along
            // with the protocol name
            if let Ok(mut socket) = WebSocket::open_with_protocols(url, &[WS_PROTOCOL, &jwt.0]) {
                // ends when the server closes the connection, or it breaks
                while let Some(Ok(received)) = socket.next().await {
                    if closed.load(Ordering::Relaxed) {
                        return;
                    }
                    let Message::Text(text) = received else {
                        continue;
                    };
                    // anything else the gateway says is none of our messages
                    if let Ok(message) = serde_json::from_str::<ServerMessage>(&text) {
                        on_message(message);
                    }
                }
            }
            wait = next_wait(wait, js_sys::Date::now() - opened_at);
            sleep(wait).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{next_wait, MAX_RECONNECT_MS, RECONNECT_MS};

    #[test]
    fn failing_connections_are_retried_less_and_less() {
        assert_eq!(next_wait(RECONNECT_MS, 0.0), 2 * RECONNECT_MS);
        assert_eq!(next_wait(MAX_RECONNECT_MS, 0.0), MAX_RECONNECT_MS);
    }

    #[test]
    fn a_working_connection_starts_over() {
        assert_eq!(next_wait(MAX_RECONNECT_MS, 120_000.0), RECONNECT_MS);
    }
}

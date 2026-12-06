//! Listening to the generation engine (ComfyUI) over its websocket, to know when
//! something new has been generated.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use futures_util::StreamExt;
use gloo_net::websocket::{futures::WebSocket, Message};
use leptos::prelude::*;
use serde_json::Value;
use wasm_bindgen_futures::{spawn_local, JsFuture};

/// How long to wait before connecting again after the connection was lost.
const RECONNECT_AFTER_MS: i32 = 5_000;

/// The websocket address of the engine at `engine`, which may be written with
/// `http(s)://`, `ws(s)://` or no scheme at all (taken as `ws://`).
fn socket_url(engine: &str, client_id: &str) -> Option<String> {
    let engine = engine.trim().trim_end_matches('/');
    if engine.is_empty() {
        return None;
    }
    let base = if let Some(rest) = engine.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = engine.strip_prefix("http://") {
        format!("ws://{rest}")
    } else if engine.starts_with("ws://") || engine.starts_with("wss://") {
        engine.to_string()
    } else {
        format!("ws://{engine}")
    };
    Some(format!("{base}/ws?clientId={client_id}"))
}

/// Whether the engine's message `text` says something new was generated.
/// `queue` remembers the last queue length that was reported.
///
/// ComfyUI sends the `executed` and `execution_success` messages only to the
/// client that submitted the prompt, which isn't this page, so the `status`
/// message it broadcasts to everybody counts too: a queue that got shorter means
/// a job has finished.
fn is_new_output(text: &str, queue: &mut Option<u64>) -> bool {
    let Ok(message) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let data = &message["data"];
    match message["type"].as_str() {
        Some("execution_success") => true,
        // an output of any kind: images, gifs, video, audio…
        Some("executed") => data["output"].as_object().is_some_and(|output| {
            output
                .values()
                .any(|v| v.as_array().is_some_and(|a| !a.is_empty()))
        }),
        Some("status") => {
            let remaining = data["status"]["exec_info"]["queue_remaining"].as_u64();
            let previous = std::mem::replace(queue, remaining);
            matches!((previous, remaining), (Some(before), Some(now)) if now < before)
        }
        _ => false,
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

/// Connects to the engine at `engine` and calls `on_output` whenever it reports
/// something new. Connects again when the connection is lost, and stops when the
/// calling component is unmounted. Does nothing if `engine` is empty.
pub fn on_new_output(engine: &str, on_output: impl Fn() + 'static) {
    let client_id = format!("plap-frontend-{}", (js_sys::Math::random() * 1e9) as u64);
    let Some(url) = socket_url(engine, &client_id) else {
        return;
    };
    let closed = Arc::new(AtomicBool::new(false));
    on_cleanup({
        let closed = closed.clone();
        move || closed.store(true, Ordering::Relaxed)
    });

    spawn_local(async move {
        while !closed.load(Ordering::Relaxed) {
            if let Ok(mut socket) = WebSocket::open(&url) {
                let mut queue = None;
                // ends when the engine closes the connection, or it breaks
                while let Some(Ok(message)) = socket.next().await {
                    if closed.load(Ordering::Relaxed) {
                        return;
                    }
                    // the binary ones are previews
                    if let Message::Text(text) = message {
                        if is_new_output(&text, &mut queue) {
                            on_output();
                        }
                    }
                }
            }
            sleep(RECONNECT_AFTER_MS).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{is_new_output, socket_url};

    fn status(remaining: u64) -> String {
        format!(
            r#"{{"type":"status","data":{{"status":{{"exec_info":{{"queue_remaining":{remaining}}}}}}}}}"#
        )
    }

    #[test]
    fn the_address_gets_a_websocket_scheme() {
        let url = |engine| socket_url(engine, "me");
        assert_eq!(
            url("http://host:8188").as_deref(),
            Some("ws://host:8188/ws?clientId=me")
        );
        assert_eq!(
            url("https://host/").as_deref(),
            Some("wss://host/ws?clientId=me")
        );
        assert_eq!(
            url("ws://host:1").as_deref(),
            Some("ws://host:1/ws?clientId=me")
        );
        assert_eq!(
            url(" host:8188 ").as_deref(),
            Some("ws://host:8188/ws?clientId=me")
        );
        assert_eq!(url(""), None);
    }

    #[test]
    fn a_shorter_queue_is_a_finished_job() {
        let mut queue = None;
        // the first report has nothing to compare with
        assert!(!is_new_output(&status(1), &mut queue));
        assert!(!is_new_output(&status(2), &mut queue));
        assert!(is_new_output(&status(1), &mut queue));
        assert!(is_new_output(&status(0), &mut queue));
        assert!(!is_new_output(&status(0), &mut queue));
    }

    #[test]
    fn outputs_are_told_from_other_messages() {
        let mut queue = None;
        let executed =
            r#"{"type":"executed","data":{"node":"9","output":{"images":[{"filename":"a.png"}]}}}"#;
        let no_output = r#"{"type":"executed","data":{"node":"3","output":{"images":[]}}}"#;
        assert!(is_new_output(executed, &mut queue));
        assert!(!is_new_output(no_output, &mut queue));
        assert!(is_new_output(
            r#"{"type":"execution_success","data":{}}"#,
            &mut queue
        ));
        assert!(!is_new_output(
            r#"{"type":"progress","data":{"value":1}}"#,
            &mut queue
        ));
        assert!(!is_new_output("not json", &mut queue));
    }
}

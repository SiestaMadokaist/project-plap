//! What the server pushes over its websocket, such as a file being uploaded into
//! the user's folder.

use std::{
    rc::Rc,
    sync::{Arc, Mutex},
    task::{ready, Poll},
};

use dto::resources::ws::{ServerMessage, WS_PROTOCOL};
use futures_util::{
    future::{self, AbortHandle},
    SinkExt, StreamExt,
};
use gloo_net::websocket::{futures::WebSocket, Message, State};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Open,
    /// lost, and tried again after a wait
    Closed,
    /// disconnected on purpose: stays so until asked to connect
    Off,
}

/// A websocket kept open for as long as the component that asked for it, unless
/// it is switched off.
#[derive(Clone, Copy)]
pub struct Connection {
    pub status: ReadSignal<Status>,
    start: StoredValue<Rc<dyn Fn()>, LocalStorage>,
    stop: StoredValue<Rc<dyn Fn()>, LocalStorage>,
}

impl Connection {
    /// Drops the current connection, or stops waiting for the next attempt, and
    /// connects right away.
    pub fn connect(&self) {
        self.start.with_value(|start| start());
    }

    /// Drops the connection and doesn't connect again until asked to.
    pub fn disconnect(&self) {
        self.stop.with_value(|stop| stop());
    }

    /// Switches it off if it is on or connecting, and on if it isn't connected.
    pub fn toggle(&self) {
        match self.status.get_untracked() {
            Status::Open | Status::Connecting => self.disconnect(),
            Status::Closed | Status::Off => self.connect(),
        }
    }
}

/// One connection, from opening it until it is lost.
async fn session(
    url: &str,
    jwt: &JWT,
    status: WriteSignal<Status>,
    on_message: &dyn Fn(ServerMessage),
) {
    // browsers can't set headers on a websocket, so the token goes along with
    // the protocol name
    let Ok(mut socket) = WebSocket::open_with_protocols(url, &[WS_PROTOCOL, &jwt.0]) else {
        return;
    };
    let mut opening = true;
    // ends when the server closes the connection, or it breaks
    future::poll_fn(|cx| {
        // ready once it is no longer connecting; nothing is ever sent
        if opening && socket.poll_ready_unpin(cx).is_ready() {
            opening = false;
            if matches!(socket.state(), State::Open) {
                status.try_set(Status::Open);
            }
        }
        loop {
            match ready!(socket.poll_next_unpin(cx)) {
                Some(Ok(Message::Text(text))) => {
                    // anything else the gateway says is none of our messages
                    if let Ok(message) = serde_json::from_str::<ServerMessage>(&text) {
                        on_message(message);
                    }
                }
                Some(Ok(Message::Bytes(_))) => {}
                Some(Err(_)) | None => return Poll::Ready(()),
            }
        }
    })
    .await;
}

/// Ends the running connection, if any, and notes which one runs now.
fn replace(running: &Mutex<Option<AbortHandle>>, next: Option<AbortHandle>) {
    // held only here, so it can't be poisoned
    if let Ok(mut current) = running.lock() {
        if let Some(previous) = std::mem::replace(&mut *current, next) {
            previous.abort();
        }
    }
}

/// Connects to `url` as the owner of `jwt` and passes on every message. Connects
/// again when the connection is lost (the server ends it after a while), and
/// stops when the calling component is unmounted. `None` if `url` is empty.
pub fn listen(
    url: &'static str,
    jwt: JWT,
    on_message: impl Fn(ServerMessage) + 'static,
) -> Option<Connection> {
    if url.is_empty() {
        return None;
    }
    let (status, set_status) = signal(Status::Connecting);
    let running = Arc::new(Mutex::new(None::<AbortHandle>));
    on_cleanup({
        let running = running.clone();
        move || replace(&running, None)
    });

    let stop: Rc<dyn Fn()> = Rc::new({
        let running = running.clone();
        move || {
            replace(&running, None);
            set_status.try_set(Status::Off);
        }
    });

    let on_message: Rc<dyn Fn(ServerMessage)> = Rc::new(on_message);
    let start: Rc<dyn Fn()> = Rc::new(move || {
        let (jwt, on_message) = (jwt.clone(), on_message.clone());
        let (connections, handle) = future::abortable(async move {
            let mut wait = RECONNECT_MS;
            loop {
                set_status.try_set(Status::Connecting);
                let opened_at = js_sys::Date::now();
                session(url, &jwt, set_status, on_message.as_ref()).await;
                set_status.try_set(Status::Closed);
                wait = next_wait(wait, js_sys::Date::now() - opened_at);
                sleep(wait).await;
            }
        });
        replace(&running, Some(handle));
        // aborted is the only way it ends
        spawn_local(async move {
            let _: Result<(), _> = connections.await;
        });
    });
    start();

    Some(Connection {
        status,
        start: StoredValue::new_local(start),
        stop: StoredValue::new_local(stop),
    })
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

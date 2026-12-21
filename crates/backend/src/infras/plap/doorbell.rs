use std::time::Duration;

use pkg::{auth::claims::JWT, types::strings::URL};
use tokio::{net::TcpStream, time::Instant};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::application::ports::clients::doorbell::{Doorbell, Ring};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// API Gateway's websocket, opened with the subprotocols `[WS_PROTOCOL, token]`. It closes an idle
/// socket after 10 minutes and any socket after 2 hours: ping well inside the first, and take the
/// second as an ordinary reconnect.
///
/// **Everything that must outlive one call of `ring` is a field**: the caller drops the future
/// whenever its poll timer fires, every 10 s. So the socket stays in `self` while it is awaited,
/// and the ping and retry times are instants, not sleeps that would start over.
///
/// TLS: build the connector with rustls's `ring` provider given explicitly. The aws crates bring a
/// second provider into this build, and rustls panics when it has to pick one by itself.
///
/// No `Debug`: it holds the token.
#[allow(dead_code)] // skeleton: nothing reads the fields yet
pub struct WsDoorbell {
    /// `None`: no server. `ring` never comes back, and the worker only polls
    url: Option<URL>,
    token: JWT,
    /// `None` while not connected
    socket: Option<Socket>,
    /// attempts to connect that failed since the last open connection
    failures: u32,
    /// no attempt to connect before this
    retry_at: Instant,
    next_ping: Instant,
    /// when anything last arrived. A connection silent past a ping or two is dead: drop it
    last_heard: Instant,
}

impl WsDoorbell {
    pub fn new(url: Option<URL>, token: JWT) -> Self {
        let now = Instant::now();
        Self {
            url,
            token,
            socket: None,
            failures: 0,
            retry_at: now,
            next_ping: now,
            last_heard: now,
        }
    }
}

/// How long to wait before the next attempt to connect: none for the first, then doubling from a
/// second, never more than a minute.
#[allow(dead_code)] // skeleton: `ring` is to call it
fn reconnect_delay(_failures: u32) -> Duration {
    todo!("doorbell: 0, then 1 s doubling, capped at 60 s")
}

/// What a text message means. Anything that is not a `WorkerMessage` is `None` and ignored (API
/// Gateway sends its own error messages down the socket).
#[allow(dead_code)] // skeleton: `ring` is to call it
fn read_ring(_text: &str) -> Option<Ring> {
    todo!("doorbell: parse WorkerMessage")
}

impl Doorbell for WsDoorbell {
    async fn ring(&mut self) -> Ring {
        todo!("doorbell: connect, ping, reconnect with backoff, wait for a ring")
    }
}

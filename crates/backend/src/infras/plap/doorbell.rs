use std::{sync::Arc, time::Duration};

use dto::resources::ws::{WorkerMessage, WS_PROTOCOL};
use futures_util::{SinkExt, StreamExt};
use pkg::{auth::claims::JWT, types::strings::URL};
use tokio::{
    net::TcpStream,
    time::{sleep_until, timeout, Instant},
};
use tokio_tungstenite::{
    connect_async_tls_with_config,
    tungstenite::{
        client::IntoClientRequest,
        http::{header::SEC_WEBSOCKET_PROTOCOL, HeaderValue},
        Message,
    },
    Connector, MaybeTlsStream, WebSocketStream,
};

use crate::application::ports::clients::doorbell::{Doorbell, Ring};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// API Gateway closes a socket idle for 10 minutes
const PING_EVERY: Duration = Duration::from_secs(60);
/// two pings went unanswered
const SILENT_FOR: Duration = Duration::from_secs(150);
/// shorter than the worker's poll, which drops the attempt
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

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
        match &url {
            Some(url) => tracing::info!("doorbell: will connect to {}", url.0),
            None => tracing::info!("doorbell: no PLAP_WS, polling only"),
        }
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
fn reconnect_delay(failures: u32) -> Duration {
    match failures {
        0 => Duration::ZERO,
        n => Duration::from_secs((1 << (n - 1).min(6)).min(60)),
    }
}

/// What a text message means. Anything that is not a `WorkerMessage` is `None` and ignored (API
/// Gateway sends its own error messages down the socket).
fn read_ring(text: &str) -> Option<Ring> {
    match serde_json::from_str(text).ok()? {
        WorkerMessage::Work => Some(Ring::Work),
    }
}

/// The error never quotes the request, which holds the token.
async fn connect(url: &URL, token: &JWT) -> Result<Socket, String> {
    let mut request = url
        .0
        .as_str()
        .into_client_request()
        .map_err(|e| e.to_string())?;
    let mut offered = HeaderValue::from_str(&format!("{WS_PROTOCOL}, {}", token.0))
        .map_err(|_| "the token cannot go in a header".to_string())?;
    offered.set_sensitive(true);
    request
        .headers_mut()
        .insert(SEC_WEBSOCKET_PROTOCOL, offered);
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = Connector::Rustls(Arc::new(tls));
    let connecting = connect_async_tls_with_config(request, None, false, Some(connector));
    match timeout(CONNECT_TIMEOUT, connecting).await {
        Ok(Ok((socket, _))) => Ok(socket),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("timed out".into()),
    }
}

impl Doorbell for WsDoorbell {
    async fn ring(&mut self) -> Ring {
        let Some(url) = &self.url else {
            return std::future::pending().await;
        };
        loop {
            let Some(socket) = &mut self.socket else {
                sleep_until(self.retry_at).await;
                match connect(url, &self.token).await {
                    Ok(socket) => {
                        let now = Instant::now();
                        self.socket = Some(socket);
                        self.failures = 0;
                        // so that a server closing at once is not asked again at once
                        self.retry_at = now + reconnect_delay(1);
                        self.next_ping = now + PING_EVERY;
                        self.last_heard = now;
                        tracing::info!("doorbell: listening on {}", url.0);
                        return Ring::Connected;
                    }
                    Err(e) => {
                        self.failures = self.failures.saturating_add(1);
                        self.retry_at = Instant::now() + reconnect_delay(self.failures);
                        tracing::warn!("doorbell: could not connect: {e}");
                    }
                }
                continue;
            };
            tokio::select! {
                // what has arrived is read before the silence is judged
                biased;
                message = socket.next() => match message {
                    Some(Ok(message)) if !message.is_close() => {
                        self.last_heard = Instant::now();
                        if let Message::Text(text) = message {
                            let shown: String = text.chars().take(200).collect();
                            tracing::info!("doorbell: received {shown}");
                            if let Some(ring) = read_ring(&text) {
                                return ring;
                            }
                        }
                    }
                    _ => {
                        tracing::info!("doorbell: the connection closed");
                        self.socket = None;
                    }
                },
                () = sleep_until(self.next_ping) => {
                    self.next_ping = Instant::now() + PING_EVERY;
                    let ping = socket.send(Message::Ping(Default::default()));
                    let dead = self.last_heard.elapsed() > SILENT_FOR
                        || !matches!(timeout(CONNECT_TIMEOUT, ping).await, Ok(Ok(())));
                    if dead {
                        tracing::info!("doorbell: the connection is silent");
                        self.socket = None;
                    }
                }
            }
        }
    }
}

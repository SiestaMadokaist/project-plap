use pkg::{auth::claims::JWT, types::strings::URL};

use crate::application::ports::clients::doorbell::{Doorbell, Ring};

/// API Gateway's websocket, opened with the subprotocols `[WS_PROTOCOL, token]`. It closes an idle
/// socket after 10 minutes and any socket after 2 hours: ping well inside the first, and take the
/// second as an ordinary reconnect. Needs a websocket client crate (`tokio-tungstenite` with
/// rustls), not added yet.
///
/// No `Debug`: it holds the token.
#[allow(dead_code)] // skeleton: nothing reads the fields yet
pub struct WsDoorbell {
    url: URL,
    token: JWT,
}

impl WsDoorbell {
    pub fn new(url: URL, token: JWT) -> Self {
        Self { url, token }
    }
}

impl Doorbell for WsDoorbell {
    async fn ring(&mut self) -> Ring {
        todo!("doorbell: connect, ping, reconnect with backoff, wait for a ring")
    }
}

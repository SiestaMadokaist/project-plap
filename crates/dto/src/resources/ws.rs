use domain::storyboard::inference::Medium;
use serde::{Deserialize, Serialize};

/// The subprotocol a client opens the websocket with, followed by its session token:
/// `new WebSocket(url, [WS_PROTOCOL, token])`. Browsers can't set headers on a websocket,
/// and a token in the url would end up in logs.
pub const WS_PROTOCOL: &str = "plap.v1";

/// What the server pushes. Clients send nothing.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(tag = "msg", rename_all = "camelCase")]
pub enum ServerMessage {
    /// An upload into the user's folder was signed. The file is being uploaded, and may
    /// not be there yet: wait a moment before showing it.
    NewFile {
        #[serde(rename = "type")]
        medium: Medium,
        /// not the presigned url: where the file can be read from
        public_url: String,
    },
}

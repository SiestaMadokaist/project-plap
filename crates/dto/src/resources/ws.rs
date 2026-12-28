use domain::{
    commands::command::ActionId,
    storyboard::{draft::DraftID, inference::Medium},
};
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
        /// the draft it is a preview of, when the upload's file name says one
        #[serde(default, skip_serializing_if = "Option::is_none")]
        draft_id: Option<DraftID>,
    },
    /// A task of one of the user's queued batches could not be done. The batch is over.
    JobFailed {
        action_id: ActionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        draft_id: Option<DraftID>,
        /// the worker's own words
        error: String,
    },
}

/// What the server pushes to a **worker**. Apart from `ServerMessage`, which is the browser's.
///
/// It is only a doorbell: it carries nothing, and one that gets lost is made up for by the worker's
/// poll.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(tag = "msg", rename_all = "camelCase")]
pub enum WorkerMessage {
    /// something was queued: ask for work
    Work,
}

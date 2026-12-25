use pkg::{auth::claims::Username, id_type, types::time::Timestamp};

// given by API Gateway to one websocket connection
id_type!(ConnectionId);

/// A websocket connection listening in a room. The room is a user's name, taken from the
/// token the connection was opened with: a client can't name a room itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsConnection {
    pub connection_id: ConnectionId,
    pub username: Username,
    /// nothing is sent to it from this moment on: its token has run out by then
    pub expire_at: Timestamp,
}

/// The room every worker listens in. Not a `Username` (they can't hold a `#`), so no user's
/// connection can be in it, and a ring for workers reaches no browser.
///
/// PARKED(single-worker): one room for all of them, and whoever asks first gets the job, with no
/// lease. Two workers would download the same thing.
pub const WORKER_ROOM: &str = "#workers";

/// A worker's websocket connection, listening in `WORKER_ROOM`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerConnection {
    pub connection_id: ConnectionId,
    /// as `WsConnection::expire_at`
    pub expire_at: Timestamp,
}

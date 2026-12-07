use domain::{errors::DomainError, ws::ConnectionId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    /// the connection no longer exists
    Gone,
}

/// Sends to an open websocket connection.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait PushClient {
    /// false where there is no websocket server to send through (local runs)
    fn enabled(&self) -> bool;
    async fn post(&self, id: &ConnectionId, data: &[u8]) -> Result<Delivery, DomainError>;
}

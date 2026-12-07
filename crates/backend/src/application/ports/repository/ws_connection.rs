use domain::ws::{ConnectionId, WsConnection};
use pkg::auth::claims::Username;

use super::error::RepositoryError;

pub type WsConnectionError = RepositoryError<ConnectionId>;

#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait WsConnectionRepository {
    async fn put(&self, connection: &WsConnection) -> Result<(), WsConnectionError>;
    /// removing one that isn't there is fine
    async fn delete(&self, id: &ConnectionId) -> Result<(), WsConnectionError>;
    /// everyone in the room of `username`
    async fn by_user(&self, username: &Username) -> Result<Vec<WsConnection>, WsConnectionError>;
}

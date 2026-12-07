use domain::{errors::DomainError, ws::ConnectionId};
use pkg::macros::trait_repos;

use crate::application::ports::repository::{
    container::HasWsConnection, ws_connection::WsConnectionRepository,
};

trait_repos!(DisconnectRepos, HasWsConnection);

pub struct DisconnectSvc<'a, R: DisconnectRepos> {
    repos: &'a R,
    connection_id: ConnectionId,
}

impl<'a, R: DisconnectRepos> DisconnectSvc<'a, R> {
    pub fn new(repos: &'a R, connection_id: ConnectionId) -> Self {
        Self {
            repos,
            connection_id,
        }
    }

    pub async fn exec(&self) -> Result<(), DomainError> {
        self.repos
            .ws_connection()
            .delete(&self.connection_id)
            .await?;
        Ok(())
    }
}

use domain::{
    errors::DomainError,
    ws::{ConnectionId, WsConnection},
};
use pkg::{
    auth::claims::JWT,
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::{container::HasTokenValidator, token::TokenValidator},
    repository::{container::HasWsConnection, ws_connection::WsConnectionRepository},
};

/// API Gateway closes a websocket after 2 hours at most
const MAX_CONNECTION_SECONDS: i64 = 2 * 60 * 60;

trait_clients!(ConnectClients, HasTokenValidator);
trait_repos!(ConnectRepos, HasWsConnection);

/// Joins a connection to the room of whoever its token says it is.
pub struct ConnectSvc<'a, R: ConnectRepos, C: ConnectClients> {
    repos: &'a R,
    clients: &'a C,
    connection_id: ConnectionId,
    token: JWT,
    now: Timestamp,
}

impl<'a, R: ConnectRepos, C: ConnectClients> ConnectSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        connection_id: ConnectionId,
        token: JWT,
        now: Timestamp,
    ) -> Self {
        Self {
            repos,
            clients,
            connection_id,
            token,
            now,
        }
    }

    pub async fn exec(&self) -> Result<(), DomainError> {
        let claims = self.clients.token_validator().validate(&self.token)?;
        let expire_at = claims.exp.0.min(self.now.0 + MAX_CONNECTION_SECONDS);
        let connection = WsConnection {
            connection_id: self.connection_id.clone(),
            username: claims.username,
            expire_at: Timestamp(expire_at),
        };
        self.repos.ws_connection().put(&connection).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pkg::auth::claims::{AuthClaims, Username};

    use super::*;
    use crate::application::ports::{
        clients::token::MockTokenValidator, repository::ws_connection::MockWsConnectionRepository,
    };

    struct Repos(MockWsConnectionRepository);
    impl HasWsConnection for Repos {
        type WsConnection = MockWsConnectionRepository;
        fn ws_connection(&self) -> &Self::WsConnection {
            &self.0
        }
    }

    struct Clients(MockTokenValidator);
    impl HasTokenValidator for Clients {
        type Validator = MockTokenValidator;
        fn token_validator(&self) -> &Self::Validator {
            &self.0
        }
    }

    fn valid_until(exp: i64) -> Clients {
        let mut validator = MockTokenValidator::new();
        validator.expect_validate().returning(move |_| {
            Ok(AuthClaims {
                username: Username("alice".into()),
                sub: "0x0".into(),
                iat: Timestamp(0),
                exp: Timestamp(exp),
            })
        });
        Clients(validator)
    }

    async fn connect(repos: &Repos, clients: &Clients) -> Result<(), DomainError> {
        let id = ConnectionId("c1".into());
        ConnectSvc::new(repos, clients, id, JWT("t".into()), Timestamp(1_000))
            .exec()
            .await
    }

    #[tokio::test]
    async fn joins_the_room_of_the_token_until_it_or_the_socket_ends() {
        // (token expiry, stored expiry)
        for (exp, stored) in [(1_500, 1_500), (100_000, 1_000 + MAX_CONNECTION_SECONDS)] {
            let mut repo = MockWsConnectionRepository::new();
            repo.expect_put()
                .withf(move |c| {
                    c.username.0 == "alice" && c.connection_id.0 == "c1" && c.expire_at.0 == stored
                })
                .once()
                .returning(|_| Ok(()));
            connect(&Repos(repo), &valid_until(exp)).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_bad_token_joins_nothing() {
        let mut validator = MockTokenValidator::new();
        validator
            .expect_validate()
            .returning(|_| Err(DomainError::NotAllowed("expired".into())));
        // a repository without expectations panics if used
        let repos = Repos(MockWsConnectionRepository::new());
        let result = connect(&repos, &Clients(validator)).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

use domain::{
    errors::DomainError,
    storyboard::{draft::DraftID, inference::Medium},
};
use dto::resources::ws::ServerMessage;
use pkg::{
    auth::claims::Username,
    macros::{trait_clients, trait_repos},
    types::time::Timestamp,
};

use crate::application::ports::{
    clients::{
        container::HasPush,
        push::{Delivery, PushClient},
    },
    repository::{container::HasWsConnection, ws_connection::WsConnectionRepository},
};

trait_clients!(NotifyClients, HasPush);
trait_repos!(NotifyRepos, HasWsConnection);

/// Tells everyone in a user's room that a file is on its way into their folder.
pub struct NotifyNewFile<'a, R: NotifyRepos, C: NotifyClients> {
    repos: &'a R,
    clients: &'a C,
    username: &'a Username,
    public_url: &'a str,
    draft_id: Option<DraftID>,
    now: Timestamp,
}

/// what the file at `url` is, going by its extension; `None` for anything not shown
fn medium_of(url: &str) -> Option<Medium> {
    let (_, extension) = url.rsplit_once('.')?;
    match extension.to_ascii_lowercase().as_str() {
        "mp4" => Some(Medium::Video),
        "png" | "jpg" | "jpeg" | "webp" => Some(Medium::Image),
        _ => None,
    }
}

impl<'a, R: NotifyRepos, C: NotifyClients> NotifyNewFile<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        username: &'a Username,
        public_url: &'a str,
        draft_id: Option<DraftID>,
        now: Timestamp,
    ) -> Self {
        Self {
            repos,
            clients,
            username,
            public_url,
            draft_id,
            now,
        }
    }

    /// One connection failing doesn't keep the message from the others.
    pub async fn exec(&self) -> Result<(), DomainError> {
        let push = self.clients.push();
        let Some(medium) = medium_of(self.public_url) else {
            return Ok(());
        };
        if !push.enabled() {
            return Ok(());
        }
        let message = serde_json::to_vec(&ServerMessage::NewFile {
            medium,
            public_url: self.public_url.to_string(),
            draft_id: self.draft_id.clone(),
        })?;
        let connections = self.repos.ws_connection();
        for connection in connections.by_user(self.username).await? {
            // its token has run out: the TTL only removes it some time later
            let delivery = if connection.expire_at.0 <= self.now.0 {
                Ok(Delivery::Gone)
            } else {
                push.post(&connection.connection_id, &message).await
            };
            match delivery {
                Ok(Delivery::Sent) => {}
                Ok(Delivery::Gone) => connections.delete(&connection.connection_id).await?,
                Err(e) => tracing::warn!("push to {} failed: {e}", connection.connection_id),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use domain::ws::{ConnectionId, WsConnection};

    use super::*;
    use crate::application::ports::{
        clients::push::MockPushClient, repository::ws_connection::MockWsConnectionRepository,
    };

    struct Repos(MockWsConnectionRepository);
    impl HasWsConnection for Repos {
        type WsConnection = MockWsConnectionRepository;
        fn ws_connection(&self) -> &Self::WsConnection {
            &self.0
        }
    }

    struct Clients(MockPushClient);
    impl HasPush for Clients {
        type Push = MockPushClient;
        fn push(&self) -> &Self::Push {
            &self.0
        }
    }

    fn connection(id: &str, expire_at: i64) -> WsConnection {
        WsConnection {
            connection_id: ConnectionId(id.into()),
            username: Username("alice".into()),
            expire_at: Timestamp(expire_at),
        }
    }

    async fn notify(repos: &Repos, clients: &Clients, url: &str) -> Result<(), DomainError> {
        let alice = Username("alice".into());
        NotifyNewFile::new(repos, clients, &alice, url, None, Timestamp(100))
            .exec()
            .await
    }

    #[tokio::test]
    async fn sends_to_the_room_and_drops_the_dead_and_expired() {
        let mut repo = MockWsConnectionRepository::new();
        repo.expect_by_user()
            .withf(|name| name.0 == "alice")
            .returning(|_| {
                Ok(vec![
                    connection("broken", 200),
                    connection("gone", 200),
                    connection("old", 100),
                    connection("live", 200),
                ])
            });
        repo.expect_delete()
            .withf(|id| id.0 == "gone" || id.0 == "old")
            .times(2)
            .returning(|_| Ok(()));
        let mut push = MockPushClient::new();
        push.expect_enabled().return_const(true);
        // never to the expired one
        push.expect_post()
            .withf(|id, data| {
                let sent: serde_json::Value = serde_json::from_slice(data).unwrap();
                id.0 != "old"
                    && sent
                        == serde_json::json!({
                            "msg": "newFile",
                            "type": "video",
                            "public_url": "https://cdn/alice/a.mp4"
                        })
            })
            .times(3)
            .returning(|id, _| match id.0.as_str() {
                "broken" => Err(DomainError::Disconnected("boom".into())),
                "gone" => Ok(Delivery::Gone),
                _ => Ok(Delivery::Sent),
            });
        notify(&Repos(repo), &Clients(push), "https://cdn/alice/a.mp4")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn nothing_is_looked_up_without_a_server_or_for_other_files() {
        let mut push = MockPushClient::new();
        push.expect_enabled().return_const(false);
        let repos = Repos(MockWsConnectionRepository::new());
        let clients = Clients(push);
        notify(&repos, &clients, "https://cdn/a.png").await.unwrap();
        notify(&repos, &clients, "https://cdn/a.txt").await.unwrap();
    }
}

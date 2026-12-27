use crate::infras::aws_error::aws_error;
use std::collections::HashMap;

use aws_sdk_dynamodb::{types::AttributeValue, Client};
use domain::ws::{ConnectionId, WorkerConnection, WsConnection, WORKER_ROOM};
use pkg::{auth::claims::Username, types::time::Timestamp};
use serde::{Deserialize, Serialize};
use serde_dynamo::{from_item, to_item};

use crate::application::ports::repository::{
    error::RepositoryError,
    worker_room::WorkerRoomRepository,
    ws_connection::{WsConnectionError, WsConnectionRepository},
};

/// GSI whose partition key is `username`: the members of a room.
const USERNAME_INDEX: &str = "username";

#[derive(Debug, Serialize, Deserialize)]
struct Item {
    // partition key: all `$disconnect` is told is the connection
    connection_id: String,
    username: Username,
    // the table's TTL attribute, unix seconds
    expire_at: Timestamp,
}

pub struct DDBWsConnectionRepository {
    client: Client,
    table: String,
}

impl DDBWsConnectionRepository {
    pub fn new(client: Client, table: String) -> Self {
        Self { client, table }
    }
}

impl WsConnectionRepository for DDBWsConnectionRepository {
    async fn put(&self, connection: &WsConnection) -> Result<(), WsConnectionError> {
        let item = to_item(Item {
            connection_id: connection.connection_id.0.clone(),
            username: connection.username.clone(),
            expire_at: connection.expire_at,
        })
        .map_err(|e| RepositoryError::Serialize(e.to_string()))?;
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?;
        Ok(())
    }

    async fn delete(&self, id: &ConnectionId) -> Result<(), WsConnectionError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .key("connection_id", AttributeValue::S(id.0.clone()))
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?;
        Ok(())
    }

    async fn by_user(&self, username: &Username) -> Result<Vec<WsConnection>, WsConnectionError> {
        let out = self
            .client
            .query()
            .table_name(&self.table)
            .index_name(USERNAME_INDEX)
            .key_condition_expression("username = :username")
            .expression_attribute_values(":username", AttributeValue::S(username.0.clone()))
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?;
        out.items
            .unwrap_or_default()
            .into_iter()
            .map(|item| {
                let item: Item =
                    from_item(item).map_err(|e| RepositoryError::Serialize(e.to_string()))?;
                Ok(WsConnection {
                    connection_id: ConnectionId(item.connection_id),
                    username: item.username,
                    expire_at: item.expire_at,
                })
            })
            .collect()
    }
}

fn worker_connection(
    item: &HashMap<String, AttributeValue>,
) -> Result<WorkerConnection, WsConnectionError> {
    let broken = |name: &str| RepositoryError::Serialize(format!("a connection without {name}"));
    let id = item
        .get("connection_id")
        .and_then(|v| v.as_s().ok())
        .ok_or_else(|| broken("connection_id"))?;
    let expire_at = item
        .get("expire_at")
        .and_then(|v| v.as_n().ok())
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| broken("expire_at"))?;
    Ok(WorkerConnection {
        connection_id: ConnectionId(id.clone()),
        expire_at: Timestamp(expire_at),
    })
}

/// `username` holds `WORKER_ROOM`, so it must be read as text, not as a `Username`.
impl WorkerRoomRepository for DDBWsConnectionRepository {
    async fn join(&self, connection: &WorkerConnection) -> Result<(), WsConnectionError> {
        let expire_at = connection.expire_at.0.to_string();
        self.client
            .put_item()
            .table_name(&self.table)
            .item(
                "connection_id",
                AttributeValue::S(connection.connection_id.0.clone()),
            )
            .item("username", AttributeValue::S(WORKER_ROOM.into()))
            .item("expire_at", AttributeValue::N(expire_at))
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?;
        Ok(())
    }

    async fn members(&self) -> Result<Vec<WorkerConnection>, WsConnectionError> {
        let out = self
            .client
            .query()
            .table_name(&self.table)
            .index_name(USERNAME_INDEX)
            .key_condition_expression("username = :username")
            .expression_attribute_values(":username", AttributeValue::S(WORKER_ROOM.into()))
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?;
        out.items
            .unwrap_or_default()
            .iter()
            .map(worker_connection)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DynamoDB's TTL silently ignores anything but a number of unix seconds
    #[test]
    fn expire_at_is_stored_as_the_number_ttl_reads() {
        let item: std::collections::HashMap<String, AttributeValue> = to_item(Item {
            connection_id: "c".into(),
            username: Username("alice".into()),
            expire_at: Timestamp(1_796_262_345),
        })
        .unwrap();
        assert_eq!(item["expire_at"], AttributeValue::N("1796262345".into()));
    }
}

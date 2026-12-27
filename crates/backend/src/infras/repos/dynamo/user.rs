use crate::infras::aws_error::aws_error;
use aws_sdk_dynamodb::{
    types::{AttributeValue, ReturnValue},
    Client,
};
use serde::{Deserialize, Serialize};
use serde_dynamo::{from_item, to_item};

use crate::application::ports::repository::{
    error::RepositoryError,
    user::{UserError, UserRepository},
};
use domain::user::{AllowedModel, Role, User};
use pkg::{
    auth::claims::Username,
    comfy::workflow::template::Loader,
    types::{
        crypto::Eth0x,
        strings::StringFormat,
        time::{Second, Timestamp, TimestampMS},
    },
};

/// GSI whose partition key is the `address` attribute.
const ADDRESS_INDEX: &str = "address";

/// domain keeps wall-clock seconds; the DynamoDB record stores milliseconds.
fn to_ms(ts: Timestamp) -> TimestampMS {
    TimestampMS(ts.0 * 1_000)
}
fn to_secs(ms: TimestampMS) -> Timestamp {
    Timestamp(ms.0 / 1_000)
}

#[derive(Debug, Serialize, Deserialize)]
struct UserItem {
    // partition key
    username: Username,
    // GSI `address` partition key
    address: Eth0x,
    #[serde(rename = "createdAt")]
    created_at: TimestampMS,
    // absent until activated / first login - kept absent (not NULL) so the
    // `attribute_not_exists(lastLogin)` guard in `login` works.
    #[serde(
        rename = "activatedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    activated_at: Option<TimestampMS>,
    #[serde(rename = "lastLogin", default, skip_serializing_if = "Option::is_none")]
    last_login: Option<TimestampMS>,
    // `creator` or `worker`; kept by hand. Absent means creator.
    #[serde(default)]
    role: Role,
    // the models the user may run, kept by hand: a list of `{ file, loader, family }` maps
    #[serde(default)]
    models: Vec<AllowedModel>,
    // seconds a worker takes a proof after the api made it; absent means the default
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attribution_ttl: Option<Second>,
    // the owner of the project; kept by hand, absent means no
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_owner: bool,
}

impl From<&User> for UserItem {
    fn from(u: &User) -> Self {
        Self {
            username: u.username.clone(),
            address: u.address.clone(),
            created_at: to_ms(u.created_at),
            activated_at: u.activated_at.map(to_ms),
            last_login: u.last_login.map(to_ms),
            role: u.role,
            models: u.models.clone(),
            attribution_ttl: u.attribution_ttl,
            is_owner: u.is_owner,
        }
    }
}

impl From<UserItem> for User {
    fn from(item: UserItem) -> Self {
        User {
            username: item.username,
            address: item.address,
            created_at: to_secs(item.created_at),
            activated_at: item.activated_at.map(to_secs),
            last_login: item.last_login.map(to_secs),
            role: item.role,
            // LoRAs come from saved models only: ones still on the row are not read
            models: item
                .models
                .into_iter()
                .filter(|m| m.loader != Loader::Lora)
                .collect(),
            attribution_ttl: item.attribution_ttl,
            is_owner: item.is_owner,
        }
    }
}

pub struct DDBUserRepository {
    client: Client,
    table: String,
}

impl DDBUserRepository {
    pub fn new(client: Client, table: String) -> Self {
        Self { client, table }
    }
}

impl UserRepository for DDBUserRepository {
    async fn usernames(&self) -> Result<Vec<Username>, UserError> {
        let out = self
            .client
            .scan()
            .table_name(&self.table)
            .projection_expression("#username")
            .expression_attribute_names("#username", "username")
            .limit(10)
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?;

        out.items
            .unwrap_or_default()
            .into_iter()
            .map(|item| {
                #[derive(Deserialize)]
                struct Row {
                    username: Username,
                }
                from_item::<_, Row>(item)
                    .map(|row| row.username)
                    .map_err(|e| RepositoryError::Serialize(e.to_string()))
            })
            .collect()
    }

    async fn get(&self, id: &Username) -> Result<User, UserError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .key("username", AttributeValue::S(id.0.clone()))
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?;

        let item = out
            .item
            .ok_or_else(|| RepositoryError::NotFound(id.clone()))?;
        let user_item: UserItem =
            from_item(item).map_err(|e| RepositoryError::Serialize(e.to_string()))?;
        Ok(user_item.into())
    }

    async fn put(&self, user: &User) -> Result<(), UserError> {
        let av_map =
            to_item(UserItem::from(user)).map_err(|e| RepositoryError::Serialize(e.to_string()))?;
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(av_map))
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?;

        Ok(())
    }

    async fn delete(&self, id: &Username) -> Result<(), UserError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .key("username", AttributeValue::S(id.0.clone()))
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?;

        Ok(())
    }

    async fn find(&self, address: &Eth0x) -> Result<User, UserError> {
        let s = address.get().as_str().to_string();
        let result = self
            .client
            .query()
            .table_name(&self.table)
            .index_name(ADDRESS_INDEX)
            .key_condition_expression("address = :address")
            .expression_attribute_values(":address", AttributeValue::S(s.clone()))
            .limit(1)
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(aws_error(e)))?
            .items
            .unwrap_or_default()
            .into_iter()
            .next()
            .ok_or_else(|| RepositoryError::Conflict(s.clone()));
        let item = result?;
        let user_item: UserItem =
            from_item(item).map_err(|e| RepositoryError::Serialize(e.to_string()))?;
        Ok(user_item.into())
    }

    async fn login(&self, address: &Eth0x, iat: Timestamp) -> Result<User, UserError> {
        let user = self.find(address).await?;
        if user.activated_at.is_none() {
            return Err(RepositoryError::Conflict(format!(
                "user {} is not activated",
                user.username
            )));
        }

        let iat_ms = to_ms(iat).0;
        let out = self
            .client
            .update_item()
            .table_name(&self.table)
            .key("username", AttributeValue::S(user.username.0.clone()))
            // monotonic last_login: reject a stale or replayed `iat`. Enforced here rather
            // than read-then-write so two concurrent logins can't both pass.
            .condition_expression("attribute_not_exists(lastLogin) OR lastLogin < :iat")
            .update_expression("SET lastLogin = :iat")
            .expression_attribute_values(":iat", AttributeValue::N(iat_ms.to_string()))
            .return_values(ReturnValue::AllNew)
            .send()
            .await
            .map_err(|e| match e.as_service_error() {
                Some(se) if se.is_conditional_check_failed_exception() => {
                    RepositoryError::Conflict(format!(
                        "login timestamp {} is not newer than the last login",
                        iat.0
                    ))
                }
                _ => RepositoryError::Disconnected(aws_error(e)),
            })?;

        let item = out
            .attributes
            .ok_or_else(|| RepositoryError::Serialize("update returned no attributes".into()))?;
        let user_item: UserItem =
            from_item(item).map_err(|e| RepositoryError::Serialize(e.to_string()))?;
        Ok(user_item.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loras_on_the_row_are_not_read() {
        let row = serde_json::json!({
            "username": "alice",
            "address": "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266",
            "createdAt": 0,
            "models": [
                {"file": "h3.safetensors", "loader": "unet", "family": "minimax"},
                {"file": "style.safetensors", "loader": "lora", "family": "anima"},
            ],
        });
        let user = User::from(serde_json::from_value::<UserItem>(row).unwrap());
        let files: Vec<_> = user.models.iter().map(|m| m.file.as_str()).collect();
        assert_eq!(files, ["h3.safetensors"]);
    }
}

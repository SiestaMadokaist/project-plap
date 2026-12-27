use crate::infras::aws_error::aws_error;
use std::collections::HashMap;

use aws_sdk_dynamodb::{error::ProvideErrorMetadata, types::AttributeValue, Client};
use domain::{
    errors::DomainError,
    saved_model::{SavedModel, SavedModelId},
};
use pkg::auth::claims::Username;
use serde_dynamo::{from_item, to_item};

use crate::application::ports::repository::saved_model::SavedModelRepository;

type Item = HashMap<String, AttributeValue>;

fn s(value: impl ToString) -> AttributeValue {
    AttributeValue::S(value.to_string())
}

fn serialize(e: impl ToString) -> DomainError {
    DomainError::Serialize(e.to_string())
}

fn failed(e: impl std::error::Error + ProvideErrorMetadata) -> DomainError {
    DomainError::ApiError(format!("saved models: {}", aws_error(e)))
}

fn key(owner: &Username, id: &SavedModelId) -> Item {
    Item::from([
        ("username".to_string(), s(&owner.0)),
        ("id".to_string(), s(id.sort_key())),
    ])
}

/// The model's own fields, beside the key.
fn item_of(owner: &Username, model: &SavedModel) -> Result<Item, DomainError> {
    let mut item: Item = to_item(model).map_err(serialize)?;
    item.extend(key(owner, &model.id));
    Ok(item)
}

/// `username` and the sort key `id` are not fields of `SavedModel`, and are passed over.
fn model_of(item: Item) -> Result<SavedModel, DomainError> {
    from_item(item).map_err(serialize)
}

/// `<stage>-saved_models`, keyed by `username` then `id` (`SavedModelId::sort_key`): `vendor`,
/// the vendor's ids (civitai: `version`), `name`, `baseModel`, `folder`, and `size` when known. `list` is a Query of one user's rows.
pub struct DDBSavedModelRepository {
    client: Client,
    table: String,
}

impl DDBSavedModelRepository {
    pub fn new(client: Client, table: String) -> Self {
        Self { client, table }
    }
}

impl SavedModelRepository for DDBSavedModelRepository {
    async fn list(&self, owner: &Username) -> Result<Vec<SavedModel>, DomainError> {
        let mut models = Vec::new();
        let mut from = None;
        loop {
            let out = self
                .client
                .query()
                .table_name(&self.table)
                .key_condition_expression("username = :owner")
                .expression_attribute_values(":owner", s(&owner.0))
                .set_exclusive_start_key(from)
                .send()
                .await
                .map_err(failed)?;
            for item in out.items.unwrap_or_default() {
                models.push(model_of(item)?);
            }
            match out.last_evaluated_key {
                Some(key) => from = Some(key),
                None => break,
            }
        }
        models.sort_by_cached_key(|model| model.name.to_lowercase());
        Ok(models)
    }

    async fn put(&self, owner: &Username, model: &SavedModel) -> Result<(), DomainError> {
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item_of(owner, model)?))
            .send()
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn delete(&self, owner: &Username, id: &SavedModelId) -> Result<(), DomainError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(key(owner, id)))
            .send()
            .await
            .map_err(failed)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pkg::{civitai::typing::ModelCategory, id::InferenceModelId};

    use super::*;

    #[test]
    fn a_row_is_keyed_by_owner_and_vendor_and_reads_back() {
        let model = SavedModel {
            id: SavedModelId::Civitai {
                version: InferenceModelId(12),
            },
            name: "A - v1".into(),
            base_model: "Anima".into(),
            folder: ModelCategory::Loras,
            filename: Some("a.safetensors".into()),
            family: Some("anima".into()),
            page: None,
            size: None,
        };
        let item = item_of(&Username("alice".into()), &model).unwrap();
        assert_eq!(item["username"], s("alice"));
        assert_eq!(item["id"], s("civitai#12"));
        assert_eq!(item["vendor"], s("civitai"));
        let read = model_of(item).unwrap();
        assert_eq!(
            serde_json::to_value(read).unwrap(),
            serde_json::to_value(model).unwrap()
        );
    }
}

use aws_sdk_dynamodb::{
    operation::{put_item::builders::PutItemFluentBuilder, query::builders::QueryFluentBuilder},
    types::{AttributeValue, ReturnValue},
    Client,
};
use serde::{Deserialize, Serialize};
use serde_dynamo::aws_sdk_dynamodb_1::{from_item, to_item};

use crate::application::ports::repository::{
    agent_command::{AgentCommandError, AgentCommandRepository},
    error::RepositoryError,
};
use domain::commands::command::{ActionId, CommandDomain, CommandStage, Progression};

pub struct DDBAgentCommandRepository {
    client: Client,
    table: String,
}

impl DDBAgentCommandRepository {
    pub fn new(client: Client, table: String) -> Self {
        tracing::info!("connecting to table: {}", table);
        Self { client, table }
    }
}

#[allow(clippy::upper_case_acronyms)]
#[derive(Debug, Clone, Copy)]
enum GSI {
    StagePriority,
}

impl From<GSI> for String {
    fn from(value: GSI) -> Self {
        let s = match value {
            GSI::StagePriority => "stage-priority",
        };
        String::from(s)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AgentCommandDDB(pub CommandDomain);

impl DDBAgentCommandRepository {
    fn query(&self) -> QueryFluentBuilder {
        self.client.query().table_name(&self.table)
    }

    fn put(&self, command: CommandDomain) -> Result<PutItemFluentBuilder, AgentCommandError> {
        let item = AgentCommandDDB(command);
        let av_map = to_item(item).map_err(|e| {
            tracing::error!(error = %e, debug = ?e, "mapping item failed");
            RepositoryError::Serialize(e.to_string())
        })?;
        Ok(self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(av_map)))
    }
}

impl AgentCommandRepository for DDBAgentCommandRepository {
    async fn delete(&self, id: &ActionId) -> Result<(), AgentCommandError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .key("action_id", AttributeValue::S(id.clone().into()))
            .send()
            .await
            .map_err(|x| AgentCommandError::Disconnected(x.to_string()))?;
        tracing::debug!("deleted: {}", id);
        Ok(())
    }

    async fn insert(&self, command: CommandDomain) -> Result<ActionId, AgentCommandError> {
        let action_id = command.action_id.clone();
        self.put(command)?.send().await.map_err(|e| {
            tracing::error!(error = %e, debug = ?e, "put_item failed");
            RepositoryError::Disconnected(e.to_string())
        })?;
        Ok(action_id)
    }

    async fn insert_new(&self, command: CommandDomain) -> Result<ActionId, AgentCommandError> {
        let action_id = command.action_id.clone();
        self.put(command)?
            .condition_expression("attribute_not_exists(action_id)")
            .send()
            .await
            .map_err(|e| {
                let taken = e
                    .as_service_error()
                    .is_some_and(|x| x.is_conditional_check_failed_exception());
                if taken {
                    return RepositoryError::Conflict(format!("{} already exists", action_id));
                }
                tracing::error!(error = %e, debug = ?e, "put_item failed");
                RepositoryError::Disconnected(e.to_string())
            })?;
        Ok(action_id)
    }

    /**
     * returns commands that is not completed
     * including the one that's currently running
     * and those that's still queueing
     */
    async fn by_stage(
        &self,
        stage: CommandStage,
        limit: i32,
    ) -> Result<Vec<CommandDomain>, AgentCommandError> {
        // let in_progress: String = CommandStage::InProgress.into();
        let query = self
            .query()
            .key_condition_expression("stage = :stage")
            .expression_attribute_values(":stage", AttributeValue::S(stage.into()))
            .index_name(GSI::StagePriority)
            .limit(limit);
        let result = query.send().await.map_err(|e| {
            RepositoryError::Disconnected(["it fails here".to_string(), e.to_string()].join("\n"))
        })?;
        let items = result.items.unwrap_or_default();
        let serialized = items.iter().map(|item| {
            from_item::<CommandDomain>(item.clone()).map_err(|e| {
                tracing::error!(error = %e, item = ?item, "failed to deserialize DynamoDB item");
                RepositoryError::Serialize(e.to_string())
            })
        });
        let collected =
            serialized.collect::<Result<Vec<CommandDomain>, RepositoryError<ActionId>>>()?;
        Ok(collected)
    }

    async fn get(&self, id: &ActionId) -> Result<CommandDomain, AgentCommandError> {
        let item = self
            .query()
            .key_condition_expression("action_id = :action_id")
            .expression_attribute_values(":action_id", AttributeValue::S(id.clone().into()))
            .consistent_read(true)
            .limit(1)
            .send()
            .await
            .map_err(|e| RepositoryError::Disconnected(e.to_string()))?
            .items
            .unwrap_or_default()
            .into_iter()
            .next()
            .ok_or_else(|| AgentCommandError::NotFound(id.clone()))?;

        from_item::<CommandDomain>(item).map_err(|e| RepositoryError::Serialize(e.to_string()))
    }

    /// writes the progress and the stage that follows from it, leaving the other
    /// fields (e.g. a priority changed in the meantime) alone.
    async fn set_progress(
        &self,
        id: &ActionId,
        progress: &Progression,
    ) -> Result<CommandDomain, AgentCommandError> {
        let stage = if progress.is_failed() {
            CommandStage::Failed
        } else if progress.is_done() {
            CommandStage::Completed
        } else {
            CommandStage::InProgress
        };
        let av_map = to_item(progress).map_err(|e| RepositoryError::Serialize(e.to_string()))?;
        let output = self
            .client
            .update_item()
            .table_name(&self.table)
            .key("action_id", AttributeValue::S(id.0.clone()))
            .update_expression("SET #progress = :progress, #stage = :stage")
            // without it, updating a deleted command would create a broken one
            .condition_expression("attribute_exists(action_id)")
            .expression_attribute_names("#progress", "progress")
            .expression_attribute_names("#stage", "stage")
            .expression_attribute_values(":progress", AttributeValue::M(av_map))
            .expression_attribute_values(":stage", AttributeValue::S(stage.into()))
            .return_values(ReturnValue::AllNew)
            .send()
            .await
            .map_err(|e| {
                let gone = e
                    .as_service_error()
                    .is_some_and(|x| x.is_conditional_check_failed_exception());
                if gone {
                    return RepositoryError::NotFound(id.clone());
                }
                tracing::error!(error = %e, debug = ?e, "update progress failed");
                RepositoryError::Disconnected(e.to_string())
            })?;
        let attributes = output
            .attributes
            .ok_or_else(|| RepositoryError::NotFound(id.clone()))?;
        from_item::<CommandDomain>(attributes)
            .map_err(|e| RepositoryError::Serialize(e.to_string()))
    }
}

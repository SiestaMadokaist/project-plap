//! Live test of the DynamoDB command queue against dynamodb-local. Not run by
//! `cargo test` on its own: `make dynamo`, then
//! `DYNAMODB_URL=http://localhost:40000 cargo test -p backend --test agent_command_integration -- --ignored`
//! It creates its own table and deletes it again.

use aws_sdk_dynamodb::{
    config::{BehaviorVersion, Credentials, Region},
    types::{
        AttributeDefinition, BillingMode, GlobalSecondaryIndex, KeySchemaElement, KeyType,
        Projection, ProjectionType, ScalarAttributeType,
    },
    Client,
};
use backend::{
    application::ports::repository::{
        agent_command::AgentCommandRepository, error::RepositoryError,
    },
    infras::repos::dynamo::agent_command::DDBAgentCommandRepository,
};
use domain::{
    commands::command::{ActionId, CommandDomain, CommandStage},
    errors::DomainError,
    storyboard::{
        inference::{InferenceArgs, T2I},
        prepared::Prepared,
    },
};
use pkg::{
    prompt::{base::Compiled, evaluated::Evaluated},
    types::{
        time::Timestamp,
        unit::{Counter, Px},
    },
};

async fn create_table(client: &Client, table: &str) {
    let attribute = |name: &str, tipe| {
        AttributeDefinition::builder()
            .attribute_name(name)
            .attribute_type(tipe)
            .build()
            .expect("complete")
    };
    let key = |name: &str, tipe| {
        KeySchemaElement::builder()
            .attribute_name(name)
            .key_type(tipe)
            .build()
            .expect("complete")
    };
    let index = GlobalSecondaryIndex::builder()
        .index_name("stage-priority")
        .key_schema(key("stage", KeyType::Hash))
        .key_schema(key("priority", KeyType::Range))
        .projection(
            Projection::builder()
                .projection_type(ProjectionType::All)
                .build(),
        )
        .build()
        .expect("complete");
    client
        .create_table()
        .table_name(table)
        .billing_mode(BillingMode::PayPerRequest)
        .attribute_definitions(attribute("action_id", ScalarAttributeType::S))
        .attribute_definitions(attribute("stage", ScalarAttributeType::S))
        .attribute_definitions(attribute("priority", ScalarAttributeType::N))
        .key_schema(key("action_id", KeyType::Hash))
        .global_secondary_indexes(index)
        .send()
        .await
        .expect("table is created");
}

async fn scenario(repo: &DDBAgentCommandRepository) {
    let task = Prepared {
        output_stem: None,
        workflow: None,
        models: Default::default(),
        evaluated: Evaluated::new(Compiled("a scene".into())),
        keyword: Default::default(),
        draft_id: None,
        args: InferenceArgs::Anima(T2I {
            height: Px(512),
            width: Px(512),
            n: Counter(1),
            step: Counter(1),
            loras: Vec::new(),
        }),
    };
    let id = ActionId("batch".into());
    let command = CommandDomain::inference(id.clone(), vec![task; 2], 5, Timestamp::now())
        .expect("has tasks");
    repo.insert_new(command.clone()).await.expect("inserted");
    assert!(matches!(
        repo.insert_new(command.clone()).await,
        Err(RepositoryError::Conflict(_))
    ));

    let mut progress = command.progress.clone();
    progress.increment();
    let updated = repo.set_progress(&id, &progress).await.expect("partial");
    assert_eq!(updated.progress.next_index(), 1);
    assert!(matches!(updated.stage, CommandStage::InProgress));
    let stored = repo.get(&id).await.expect("stored");
    assert_eq!(stored.progress.next_index(), 1);

    progress.increment();
    let updated = repo.set_progress(&id, &progress).await.expect("done");
    assert!(updated.progress.is_done());
    assert!(matches!(updated.stage, CommandStage::Completed));
    let left = repo.by_stage(CommandStage::InProgress, 10).await;
    assert!(left.expect("query").is_empty());

    progress.fail(&DomainError::NotImplemented);
    let updated = repo.set_progress(&id, &progress).await.expect("failed");
    assert!(updated.progress.is_failed());
    assert!(matches!(updated.stage, CommandStage::Failed));

    repo.delete(&id).await.expect("deleted");
    assert!(matches!(
        repo.set_progress(&id, &progress).await,
        Err(RepositoryError::NotFound(_))
    ));
    assert!(matches!(
        repo.get(&id).await,
        Err(RepositoryError::NotFound(_))
    ));
}

#[ignore = "requires dynamodb-local at DYNAMODB_URL"]
#[tokio::test]
async fn records_progress() {
    let url = std::env::var("DYNAMODB_URL").expect("DYNAMODB_URL must be set");
    let config = aws_sdk_dynamodb::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .endpoint_url(url)
        .region(Region::new("ap-southeast-1"))
        .credentials_provider(Credentials::new("local", "local", None, None, "test"))
        .build();
    let client = Client::from_conf(config);
    let table = format!("test-agent_commands-{}", uuid::Uuid::new_v4());
    create_table(&client, &table).await;
    let repo = DDBAgentCommandRepository::new(client.clone(), table.clone());
    // in a task, so the table is removed even when an assertion fails
    let result = tokio::spawn(async move { scenario(&repo).await }).await;
    client
        .delete_table()
        .table_name(&table)
        .send()
        .await
        .expect("table is deleted");
    result.expect("scenario passes");
}

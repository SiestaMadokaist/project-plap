use std::sync::Arc;

use aws_config::SdkConfig;
use backend::{
    application::ports::repository::container::{
        HasAgentCommand, HasBillingCache, HasHotReload, HasPreset, HasRecipe, HasSavedModel,
        HasStoryTemplate, HasUser, HasWorker, HasWorkerRoom, HasWsConnection,
    },
    constant::ddb::DDBTable,
    infras::{
        repos::{
            dynamo::{
                agent_command::DDBAgentCommandRepository, hotreload::DDBHotReloadRepository,
                saved_model::DDBSavedModelRepository, user::DDBUserRepository,
                worker::DDBWorkerRepository, ws_connection::DDBWsConnectionRepository,
            },
            multi::{
                billing::S3BillingCache, preset::S3PresetRepository, recipe::S3RecipeRepository,
                story::S3StoryRepository,
            },
        },
        storage::s3::S3Storage,
    },
};

use domain::storage::StoragePrefix;

use crate::env::ApiEnv;

pub struct ApiRepos {
    agent_command: DDBAgentCommandRepository,
    hotreload: DDBHotReloadRepository,
    user: DDBUserRepository,
    worker: DDBWorkerRepository,
    story: S3StoryRepository,
    preset: S3PresetRepository,
    recipe: S3RecipeRepository,
    saved_model: DDBSavedModelRepository,
    billing: S3BillingCache,
    ws_connection: DDBWsConnectionRepository,
}

impl ApiRepos {
    pub fn arc(env: &ApiEnv, config: &SdkConfig) -> Arc<Self> {
        Arc::new(Self::new(env, config))
    }

    pub fn new(env: &ApiEnv, config: &SdkConfig) -> Self {
        let stage = env.stage();
        let client = aws_sdk_dynamodb::Client::new(config);
        // the stories and the presets are kept in the same bucket and root folder
        let storage = S3Storage::new(
            config.clone(),
            env.template_region,
            env.template_bucket.clone(),
            env.template_rootdir.clone(),
            "tmp/".into(),
            10 * 1024 * 1024,
            None,
        );
        Self {
            agent_command: DDBAgentCommandRepository::new(
                client.clone(),
                DDBTable::AgentCommands.table_name(stage),
            ),
            hotreload: DDBHotReloadRepository::new(
                client.clone(),
                DDBTable::HotReloads.table_name(stage),
            ),
            user: DDBUserRepository::new(client.clone(), DDBTable::Users.table_name(stage)),
            worker: DDBWorkerRepository::new(client.clone(), DDBTable::Workers.table_name(stage)),
            story: S3StoryRepository::new(storage.clone()),
            preset: S3PresetRepository::new(storage),
            recipe: S3RecipeRepository::new(S3Storage::new(
                config.clone(),
                env.recipe_region,
                env.recipe_bucket.clone(),
                env.recipe_rootdir.clone(),
                "tmp/".into(),
                1024 * 1024,
                None,
            )),
            saved_model: DDBSavedModelRepository::new(
                client.clone(),
                DDBTable::SavedModels.table_name(stage),
            ),
            // its own bucket and folder, in the region Cost Explorer is in
            billing: S3BillingCache::new(S3Storage::new(
                config.clone(),
                env.billing
                    .region
                    .as_str()
                    .try_into()
                    .expect("BILLING_REGION must be a valid region"),
                env.billing.bucket.clone(),
                StoragePrefix(env.billing.rootdir.clone()),
                "tmp/".into(),
                1024 * 1024,
                None,
            )),
            ws_connection: DDBWsConnectionRepository::new(
                client.clone(),
                DDBTable::WsConnections.table_name(stage),
            ),
        }
    }
}

impl HasAgentCommand for ApiRepos {
    type AgentCommand = DDBAgentCommandRepository;
    fn agent_command(&self) -> &Self::AgentCommand {
        &self.agent_command
    }
}

impl HasHotReload for ApiRepos {
    type HotReload = DDBHotReloadRepository;
    fn hotreload(&self) -> &Self::HotReload {
        &self.hotreload
    }
}

impl HasWsConnection for ApiRepos {
    type WsConnection = DDBWsConnectionRepository;
    fn ws_connection(&self) -> &Self::WsConnection {
        &self.ws_connection
    }
}

impl HasUser for ApiRepos {
    type User = DDBUserRepository;
    fn user(&self) -> &Self::User {
        &self.user
    }
}

impl HasBillingCache for ApiRepos {
    type BillingCache = S3BillingCache;
    fn billing_cache(&self) -> &Self::BillingCache {
        &self.billing
    }
}

impl HasStoryTemplate for ApiRepos {
    type StoryTemplate = S3StoryRepository;
    fn story_template(&self) -> &Self::StoryTemplate {
        &self.story
    }
}

impl HasPreset for ApiRepos {
    type Preset = S3PresetRepository;
    fn preset(&self) -> &Self::Preset {
        &self.preset
    }
}

impl HasRecipe for ApiRepos {
    type Recipe = S3RecipeRepository;
    fn recipe(&self) -> &Self::Recipe {
        &self.recipe
    }
}

impl HasSavedModel for ApiRepos {
    type SavedModel = DDBSavedModelRepository;
    fn saved_model(&self) -> &Self::SavedModel {
        &self.saved_model
    }
}

impl HasWorker for ApiRepos {
    type Worker = DDBWorkerRepository;
    fn worker(&self) -> &Self::Worker {
        &self.worker
    }
}

/// the same table as the users' rooms
impl HasWorkerRoom for ApiRepos {
    type WorkerRoom = DDBWsConnectionRepository;
    fn worker_room(&self) -> &Self::WorkerRoom {
        &self.ws_connection
    }
}

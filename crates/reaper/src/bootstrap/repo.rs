use std::sync::Arc;

use aws_config::SdkConfig;
use backend::{
    application::ports::repository::container::HasWorker,
    constant::ddb::DDBTable,
    infras::repos::dynamo::worker::DDBWorkerRepository,
};
use pkg::enums::stage::Stage;

pub struct ReaperRepos {
    worker: DDBWorkerRepository,
}

impl ReaperRepos {
    pub fn arc(config: &SdkConfig, stage: Stage) -> Arc<Self> {
        Arc::new(Self::new(config, stage))
    }

    pub fn new(config: &SdkConfig, stage: Stage) -> Self {
        let client = aws_sdk_dynamodb::Client::new(config);
        Self {
            worker: DDBWorkerRepository::new(client, DDBTable::Workers.table_name(stage)),
        }
    }
}

impl HasWorker for ReaperRepos {
    type Worker = DDBWorkerRepository;
    fn worker(&self) -> &Self::Worker {
        &self.worker
    }
}

use std::sync::Arc;

use aws_config::SdkConfig;
use backend::{
    application::ports::repository::container::HasWorker,
    infras::repos::dynamo::worker::DDBWorkerRepository,
};
use pkg::enums::stage::Stage;

pub struct ReaperRepos {
    worker: DDBWorkerRepository,
}

impl ReaperRepos {
    pub fn arc(_config: &SdkConfig, _stage: Stage) -> Arc<Self> {
        todo!("reaper: Arc::new(Self::new(..))")
    }

    pub fn new(_config: &SdkConfig, _stage: Stage) -> Self {
        todo!("reaper: DDBWorkerRepository on the workers table (DDBTable::Workers)")
    }
}

impl HasWorker for ReaperRepos {
    type Worker = DDBWorkerRepository;
    fn worker(&self) -> &Self::Worker {
        &self.worker
    }
}

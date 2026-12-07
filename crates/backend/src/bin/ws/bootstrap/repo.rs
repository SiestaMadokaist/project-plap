use aws_config::SdkConfig;
use backend::{
    application::ports::repository::container::HasWsConnection, constant::ddb::DDBTable,
    infras::repos::dynamo::ws_connection::DDBWsConnectionRepository,
};

use crate::env::WsEnv;

pub struct WsRepos {
    ws_connection: DDBWsConnectionRepository,
}

impl WsRepos {
    pub fn new(env: &WsEnv, config: &SdkConfig) -> Self {
        let client = aws_sdk_dynamodb::Client::new(config);
        let table = DDBTable::WsConnections.table_name(env.stage());
        Self {
            ws_connection: DDBWsConnectionRepository::new(client, table),
        }
    }
}

impl HasWsConnection for WsRepos {
    type WsConnection = DDBWsConnectionRepository;
    fn ws_connection(&self) -> &Self::WsConnection {
        &self.ws_connection
    }
}

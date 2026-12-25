use serde::{Deserialize, Serialize};

use pkg::{displayable, enums::stage::Stage};

#[derive(Copy, Clone, Serialize, Deserialize)]
pub enum DDBTable {
    #[serde(rename = "agent_commands")]
    AgentCommands,
    #[serde(rename = "saved_models")]
    SavedModels,
    #[serde(rename = "hot_reloads")]
    HotReloads,
    #[serde(rename = "translations")]
    Translations,
    #[serde(rename = "users")]
    Users,
    #[serde(rename = "workers")]
    Workers,
    #[serde(rename = "ws_connections")]
    WsConnections,
}
displayable!(DDBTable);

impl DDBTable {
    pub fn table_name(&self, stage: Stage) -> String {
        let v: Vec<String> = vec![stage.into(), self.into()];
        tracing::info!("connecting to table: {}", v.join("-"));
        v.join("-")
    }
}

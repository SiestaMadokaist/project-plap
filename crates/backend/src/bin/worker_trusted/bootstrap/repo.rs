use std::sync::Arc;

use aws_sdk_dynamodb::Client;

use backend::{
    application::ports::repository::container::{HasAgentCommand, HasPromptHistory},
    constant::ddb::DDBTable::{self},
    infras::repos::{dynamo::agent_command::DDBAgentCommandRepository, prompts::PromptRepository},
};
use pkg::enums::stage::Stage;

pub struct EC2DiffusionRepo {
    agent_command: DDBAgentCommandRepository,
    prompt: PromptRepository,
}

impl EC2DiffusionRepo {
    pub fn arc(client: &Client, stage: Stage) -> Arc<Self> {
        Arc::new(Self::new(client, stage))
    }

    pub fn new(client: &Client, stage: Stage) -> Self {
        Self {
            agent_command: DDBAgentCommandRepository::new(
                client.clone(),
                DDBTable::AgentCommands.table_name(stage),
            ),
            prompt: PromptRepository::default(),
        }
    }
}

impl HasAgentCommand for EC2DiffusionRepo {
    type AgentCommand = DDBAgentCommandRepository;
    fn agent_command(&self) -> &Self::AgentCommand {
        &self.agent_command
    }
}

impl HasPromptHistory for EC2DiffusionRepo {
    type PromptHistory = PromptRepository;
    fn prompt(&self) -> &Self::PromptHistory {
        &self.prompt
    }
}

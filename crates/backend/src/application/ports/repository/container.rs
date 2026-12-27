use crate::application::ports::repository::{
    agent_command::AgentCommandRepository, billing::BillingCache, hot_reload::HotReloadRepository,
    preset::PresetRepository, prompt_history::PromptHistoryRepository, recipe::RecipeRepository,
    story::StoryTemplateRepository, translation::TranslationRepository, user::UserRepository,
    ws_connection::WsConnectionRepository,
};

pub trait HasAgentCommand {
    type AgentCommand: AgentCommandRepository;
    fn agent_command(&self) -> &Self::AgentCommand;
}
pub trait HasUser {
    type User: UserRepository;
    fn user(&self) -> &Self::User;
}

pub trait HasTranslation {
    type Translation: TranslationRepository;
    fn translation(&self) -> &Self::Translation;
}

pub trait HasHotReload {
    type HotReload: HotReloadRepository;
    fn hotreload(&self) -> &Self::HotReload;
}

pub trait HasPromptHistory {
    type PromptHistory: PromptHistoryRepository;
    fn prompt(&self) -> &Self::PromptHistory;
}

pub trait HasStoryTemplate {
    type StoryTemplate: StoryTemplateRepository;
    fn story_template(&self) -> &Self::StoryTemplate;
}

pub trait HasSavedModel {
    type SavedModel: crate::application::ports::repository::saved_model::SavedModelRepository;
    fn saved_model(&self) -> &Self::SavedModel;
}

pub trait HasRecipe {
    type Recipe: RecipeRepository;
    fn recipe(&self) -> &Self::Recipe;
}

pub trait HasPreset {
    type Preset: PresetRepository;
    fn preset(&self) -> &Self::Preset;
}

pub trait HasBillingCache {
    type BillingCache: BillingCache;
    fn billing_cache(&self) -> &Self::BillingCache;
}

pub trait HasWsConnection {
    type WsConnection: WsConnectionRepository;
    fn ws_connection(&self) -> &Self::WsConnection;
}

pub trait HasWorker {
    type Worker: crate::application::ports::repository::worker::WorkerRepository;
    fn worker(&self) -> &Self::Worker;
}

pub trait HasWorkerRoom {
    type WorkerRoom: crate::application::ports::repository::worker_room::WorkerRoomRepository;
    fn worker_room(&self) -> &Self::WorkerRoom;
}

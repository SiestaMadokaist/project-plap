use domain::{
    storage::StoragePath,
    storyboard::storyline::{Storyline, StorylineId},
};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::{resources::list::ListResponse, response::DTO};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriteTemplatePayload(pub Storyline);
json_type!(WriteTemplatePayload);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteTemplatePayload(pub StorylineId);
json_type!(DeleteTemplatePayload);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadTemplatePayload(pub StorylineId);
json_type!(ReadTemplatePayload);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadTemplateResponse(pub Storyline);

pub type ListStoryTemplate = ListResponse<StorylineId>;

impl DTO for ListStoryTemplate {}
impl DTO for WriteTemplatePayload {}
impl DTO for DeleteTemplatePayload {}
impl DTO for ReadTemplatePayload {}
impl DTO for ReadTemplateResponse {}
impl DTO for StorylineId {}
impl DTO for StoragePath {}

use domain::{
    storage::StoragePath,
    storyboard::{
        storyline::{Storyline, StorylineId},
        workflow::Theme,
    },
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

/// The stories of one theme.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListTemplatePayload {
    pub theme: Theme,
}
json_type!(ListTemplatePayload);
impl DTO for ListTemplatePayload {}

/// The ids of a theme's stories: both `v1.t2i` and `v1.i2v` if it has both.
pub type ListStoryTemplate = ListResponse<StorylineId>;

/// The themes the logged-in user keeps stories in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemesResponse {
    pub themes: Vec<Theme>,
}
json_type!(ThemesResponse);
impl DTO for ThemesResponse {}

impl DTO for ListStoryTemplate {}
impl DTO for WriteTemplatePayload {}
impl DTO for DeleteTemplatePayload {}
impl DTO for ReadTemplatePayload {}
impl DTO for ReadTemplateResponse {}
impl DTO for StorylineId {}
impl DTO for StoragePath {}

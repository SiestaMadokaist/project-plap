//! A user's presets (`domain::storyboard::preset`), kept as `<username>/presets/<name>.json`.
//! The owner is always the caller: no payload names one.

use domain::storyboard::preset::{Preset, PresetName};
use pkg::json_type;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// The names of the caller's presets, sorted by name. Not the presets: a name is all a picker
/// needs, and each one is read when it is picked.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListPresetsResponse {
    pub presets: Vec<PresetName>,
}
json_type!(ListPresetsResponse);
impl DTO for ListPresetsResponse {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadPresetPayload(pub PresetName);
json_type!(ReadPresetPayload);
impl DTO for ReadPresetPayload {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadPresetResponse(pub Preset);
impl DTO for ReadPresetResponse {}

/// Creates the preset, or replaces the one of the same name. Answers `Placeholder`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WritePresetPayload(pub Preset);
json_type!(WritePresetPayload);
impl DTO for WritePresetPayload {}

/// Answers `Placeholder`. A preset that is not there is not an error.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeletePresetPayload(pub PresetName);
json_type!(DeletePresetPayload);
impl DTO for DeletePresetPayload {}

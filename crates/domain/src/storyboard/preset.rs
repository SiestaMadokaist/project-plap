use pkg::{id_type, prompt::base::Params};

id_type!(PresetId);
pub struct Preset {
    name: PresetId,
    params: Params,
}

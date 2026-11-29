use pkg::{id_type, prompt::base::Params};

id_type!(PresetId);
pub struct Preset {
    name: PresetId,
    params: Params,
}

impl Preset {
    #[cfg(test)]
    pub(crate) fn new(name: PresetId, params: Params) -> Self {
        Self { name, params }
    }

    pub fn name(&self) -> &PresetId {
        &self.name
    }

    pub fn params(&self) -> &Params {
        &self.params
    }
}

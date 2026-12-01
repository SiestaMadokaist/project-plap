use crate::application::ports::clients::diffusions::{DiffusionClient, PromptId, PromptStatus};
use domain::{errors::DomainError, storyboard};
use pkg::comfy;

pub struct A1111 {
    base_url: String,
}

impl A1111 {
    pub fn new(base_url: String) -> Self {
        A1111 { base_url }
    }
}

#[async_trait::async_trait(?Send)]
impl DiffusionClient for A1111 {
    async fn submit(
        &self,
        _id: &PromptId,
        _params: &storyboard::prepared::Prepared,
        _workflow: &Option<comfy::workflow::api::ExportApi>,
    ) -> Result<(), DomainError> {
        let _ = &self.base_url;
        Err(DomainError::NotImplemented)
    }

    async fn status(&self, _id: &PromptId) -> Result<PromptStatus, DomainError> {
        Err(DomainError::NotImplemented)
    }
}

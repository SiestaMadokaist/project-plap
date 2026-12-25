use domain::errors::DomainError;

/// The system prompts of the language models. They are kept in a storage of their own, not in
/// this repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PromptName {
    RefineImage,
    RefineVideo,
    Translate,
}

impl PromptName {
    /// inside the prompt storage's root folder
    pub fn file(self) -> &'static str {
        match self {
            PromptName::RefineImage => "refine-image.txt",
            PromptName::RefineVideo => "refine-video.txt",
            PromptName::Translate => "translate.txt",
        }
    }
}

#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait PromptSource {
    /// never empty
    async fn prompt(&self, name: PromptName) -> Result<String, DomainError>;
}

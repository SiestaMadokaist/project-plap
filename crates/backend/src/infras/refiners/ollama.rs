use domain::{errors::DomainError, storyboard::inference::Medium};
use pkg::types::strings::URL;
use serde::{Deserialize, Serialize};

use crate::application::ports::clients::{
    prompts::{PromptName, PromptSource},
    refiner::RefinerClient,
};
use crate::infras::http_error::reqwest_error;

/// the instructions telling the model how to rewrite a scene for `medium`
fn system_prompt(medium: Medium) -> PromptName {
    match medium {
        Medium::Image => PromptName::RefineImage,
        Medium::Video => PromptName::RefineVideo,
    }
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: [ChatMessage<'a>; 2],
    think: bool,
    stream: bool,
}

#[derive(Deserialize)]
struct ChatResponse {
    message: ResponseMessage,
}

#[derive(Deserialize)]
struct ResponseMessage {
    content: String,
}

#[derive(Debug)]
pub struct OllamaRefiner<P> {
    client: reqwest::Client,
    url: URL,
    model: String,
    prompts: P,
}

impl<P: PromptSource> OllamaRefiner<P> {
    pub fn new(client: reqwest::Client, url: URL, model: String, prompts: P) -> Self {
        Self {
            client,
            url,
            model,
            prompts,
        }
    }
}

impl<P: PromptSource> RefinerClient for OllamaRefiner<P> {
    async fn refine(&self, medium: Medium, scene: &str) -> Result<String, DomainError> {
        let system = self.prompts.prompt(system_prompt(medium)).await?;
        let request = ChatRequest {
            model: &self.model,
            messages: [
                ChatMessage {
                    role: "system",
                    content: &system,
                },
                ChatMessage {
                    role: "user",
                    content: scene,
                },
            ],
            think: false, // disable reasoning on thinking models
            stream: false,
        };
        let response = self
            .client
            .post(&self.url.0)
            .json(&request)
            .send()
            .await
            .map_err(reqwest_error)?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.map_err(reqwest_error)?;
            return Err(DomainError::ApiError(format!("ollama {status}: {body}")));
        }

        let data: ChatResponse = response.json().await.map_err(reqwest_error)?;
        let content = data.message.content.trim();
        if content.is_empty() {
            return Err(DomainError::MissingContent);
        }
        Ok(content.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_medium_has_its_own_prompt() {
        assert_eq!(system_prompt(Medium::Image), PromptName::RefineImage);
        assert_eq!(system_prompt(Medium::Video), PromptName::RefineVideo);
    }
}

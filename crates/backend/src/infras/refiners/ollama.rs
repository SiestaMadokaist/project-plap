use domain::{errors::DomainError, storyboard::inference::Medium};
use pkg::types::strings::URL;
use serde::{Deserialize, Serialize};

use crate::application::ports::clients::refiner::RefinerClient;
use crate::infras::http_error::reqwest_error;

const IMAGE_PROMPT: &str = include_str!("../../../../../prompts/refine-image.txt");
const VIDEO_PROMPT: &str = include_str!("../../../../../prompts/refine-video.txt");

/// the instructions telling the model how to rewrite a scene for `medium`
fn system_prompt(medium: Medium) -> &'static str {
    match medium {
        Medium::Image => IMAGE_PROMPT,
        Medium::Video => VIDEO_PROMPT,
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
pub struct OllamaRefiner {
    client: reqwest::Client,
    url: URL,
    model: String,
}

impl OllamaRefiner {
    pub fn new(client: reqwest::Client, url: URL, model: String) -> Self {
        Self { client, url, model }
    }
}

impl RefinerClient for OllamaRefiner {
    async fn refine(&self, medium: Medium, scene: &str) -> Result<String, DomainError> {
        let request = ChatRequest {
            model: &self.model,
            messages: [
                ChatMessage {
                    role: "system",
                    content: system_prompt(medium),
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
        let (image, video) = (system_prompt(Medium::Image), system_prompt(Medium::Video));
        assert!(!image.trim().is_empty() && !video.trim().is_empty());
        assert_ne!(image, video);
        assert!(image.contains("image prompt"));
        assert!(video.contains("video prompt"));
    }
}

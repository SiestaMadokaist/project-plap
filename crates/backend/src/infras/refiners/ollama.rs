use domain::errors::DomainError;
use pkg::types::strings::URL;
use serde::{Deserialize, Serialize};

use crate::application::ports::clients::refiner::RefinerClient;
use crate::infras::http_error::reqwest_error;

const SYSTEM_PROMPT: &str = include_str!("../../../../../prompts/refiner.txt");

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
    async fn refine(&self, scene: &str) -> Result<String, DomainError> {
        let request = ChatRequest {
            model: &self.model,
            messages: [
                ChatMessage {
                    role: "system",
                    content: SYSTEM_PROMPT,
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

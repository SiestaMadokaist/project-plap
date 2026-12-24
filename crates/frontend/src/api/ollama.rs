//! An Ollama server, spoken to straight from the browser. Its shapes are Ollama's own, so they
//! live here and not in `dto`.
//!
//! PARKED(ollama-direct): nothing goes through our API, so the server has to allow this page's
//! origin (CORS, `OLLAMA_ORIGINS`).

use domain::errors::DomainError;
use gloo_net::http::{Request, Response};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortSignal, ReadableStreamDefaultReader};

pub const DEFAULT_HOST: &str = "localhost:8200";

/// The url requests go to, from what was typed: `http` unless it says otherwise.
pub fn base_url(host: &str) -> String {
    let host = host.trim().trim_end_matches('/');
    let host = if host.is_empty() { DEFAULT_HOST } else { host };
    if host.contains("://") {
        host.to_string()
    } else {
        format!("http://{host}")
    }
}

#[derive(Deserialize)]
struct Tags {
    models: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    name: String,
}

#[derive(Debug, Serialize)]
pub struct Generate {
    pub model: String,
    pub system: Option<String>,
    pub prompt: String,
    /// base64, without the `data:` prefix
    pub images: Vec<String>,
    /// whether the model reasons first. Refused by a model that can't.
    pub think: bool,
    /// whether the answer comes in pieces as it is written, rather than whole
    pub stream: bool,
}

/// An answer, or a piece of one when streaming.
#[derive(Debug, Default, Deserialize)]
pub struct Chunk {
    #[serde(default)]
    pub response: String,
    /// whether this is the last piece
    #[serde(default)]
    done: bool,
    /// what went wrong part way through a stream
    #[serde(default)]
    error: Option<String>,
}

/// What Ollama says when it refuses.
#[derive(Deserialize)]
struct Refusal {
    error: String,
}

/// The names of the models `host` has.
pub async fn models(host: &str) -> Result<Vec<String>, DomainError> {
    let base = base_url(host);
    let response = Request::get(&format!("{base}/api/tags"))
        .send()
        .await
        .map_err(|e| unreachable_host(&base, &e))?;
    let tags: Tags = read(response).await?;
    Ok(tags.models.into_iter().map(|m| m.name).collect())
}

/// Asks `host` for an answer, and gives it to `on_chunk`: once, or piece by piece when
/// `payload` asks for a stream. `signal` calls it off.
pub async fn generate(
    host: &str,
    payload: &Generate,
    signal: &AbortSignal,
    mut on_chunk: impl FnMut(Chunk),
) -> Result<(), DomainError> {
    let base = base_url(host);
    let response = Request::post(&format!("{base}/api/generate"))
        .abort_signal(Some(signal))
        .json(payload)
        .map_err(|e| DomainError::Serialize(e.to_string()))?
        .send()
        .await
        .map_err(|e| unreachable_host(&base, &e))?;
    if !payload.stream {
        on_chunk(read(response).await?);
        return Ok(());
    }
    if !response.ok() {
        return Err(refusal(response).await);
    }
    read_stream(response, on_chunk).await
}

/// Reads a stream of one JSON object a line, up to the one that says it is the last.
async fn read_stream(
    response: Response,
    mut on_chunk: impl FnMut(Chunk),
) -> Result<(), DomainError> {
    let broken = |e: JsValue| DomainError::HttpConnectionFailed(format!("the stream broke: {e:?}"));
    let body = response
        .body()
        .ok_or_else(|| DomainError::ApiError("the reply has no body".to_string()))?;
    let reader = ReadableStreamDefaultReader::new(&body).map_err(broken)?;
    let mut buffer = Vec::new();
    loop {
        let next = JsFuture::from(reader.read()).await.map_err(broken)?;
        let ended = js_sys::Reflect::get(&next, &"done".into())
            .map_err(broken)?
            .is_truthy();
        if ended {
            // cut off before the last piece
            return Err(DomainError::HttpConnectionFailed(
                "the stream ended before the answer did".to_string(),
            ));
        }
        let bytes = js_sys::Reflect::get(&next, &"value".into()).map_err(broken)?;
        buffer.extend(bytes.unchecked_into::<js_sys::Uint8Array>().to_vec());
        for line in take_lines(&mut buffer) {
            let chunk: Chunk =
                serde_json::from_slice(&line).map_err(|e| DomainError::Serialize(e.to_string()))?;
            if let Some(error) = chunk.error {
                return Err(DomainError::ApiError(error));
            }
            let done = chunk.done;
            on_chunk(chunk);
            if done {
                return Ok(());
            }
        }
    }
}

/// Takes the whole lines out of `buffer`, leaving what isn't finished. Split as bytes: a
/// piece can end in the middle of a character.
fn take_lines(buffer: &mut Vec<u8>) -> Vec<Vec<u8>> {
    let Some(end) = buffer.iter().rposition(|b| *b == b'\n') else {
        return Vec::new();
    };
    let whole: Vec<u8> = buffer.drain(..=end).collect();
    whole
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

fn unreachable_host(base: &str, error: &gloo_net::Error) -> DomainError {
    // the browser gives the same error for a server that is down and one that refuses the origin
    DomainError::HttpConnectionFailed(format!(
        "{base}: {error}. Is it running, and does it allow this page's origin (CORS)?"
    ))
}

async fn read<T: DeserializeOwned>(response: Response) -> Result<T, DomainError> {
    if !response.ok() {
        return Err(refusal(response).await);
    }
    response
        .json()
        .await
        .map_err(|e| DomainError::Serialize(e.to_string()))
}

async fn refusal(response: Response) -> DomainError {
    let status = response.status();
    let reason = response
        .json::<Refusal>()
        .await
        .map_or_else(|_| response.status_text(), |refusal| refusal.error);
    DomainError::ApiError(format!("HTTP {status}: {reason}"))
}

#[cfg(test)]
mod tests {
    use super::{base_url, take_lines};

    #[test]
    fn only_whole_lines_are_taken() {
        let mut buffer = b"one\ntwo\nthr".to_vec();
        assert_eq!(take_lines(&mut buffer), [b"one".to_vec(), b"two".to_vec()]);
        assert_eq!(buffer, b"thr");
        assert!(take_lines(&mut buffer).is_empty());
        buffer.extend(b"ee\n");
        assert_eq!(take_lines(&mut buffer), [b"three".to_vec()]);
        assert!(buffer.is_empty());
    }

    #[test]
    fn a_host_becomes_a_url() {
        assert_eq!(base_url("localhost:8200"), "http://localhost:8200");
        assert_eq!(base_url(" 10.0.0.2:11434/ "), "http://10.0.0.2:11434");
        assert_eq!(base_url("https://a.example/"), "https://a.example");
        assert_eq!(base_url("  "), "http://localhost:8200");
    }
}

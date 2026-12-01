use domain::{
    errors::DomainError,
    storyboard::{inference::InferenceArgs, prepared::Prepared},
};
use pkg::{
    comfy::workflow::api::{ExportApi, MissingNode},
    types::strings::URL,
};
use serde_json::{json, Value};

use crate::application::ports::clients::diffusions::{DiffusionClient, PromptId, PromptStatus};

/// used by tasks without a `wf_path`
const DEFAULT_WORKFLOW: &str = include_str!("../../../../../workflows/t2i-anima.json");
const CLIENT_ID: &str = "worker-trusted";

pub struct ComfyUI {
    base_url: URL,
    client: reqwest::Client,
}

impl ComfyUI {
    pub fn new(client: reqwest::Client, base_url: URL) -> Self {
        let base_url = URL(base_url.0.trim_end_matches('/').into());
        Self { base_url, client }
    }

    async fn get(&self, path: &str) -> Result<Value, DomainError> {
        self.client
            .get(self.base_url.e(path).0)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(unreachable)?
            .json()
            .await
            .map_err(unreachable)
    }
}

fn unreachable(e: reqwest::Error) -> DomainError {
    DomainError::HttpConnectionFailed(e.to_string())
}

fn invalid(message: impl Into<String>) -> DomainError {
    DomainError::ValidationError(message.into())
}

fn missing(node: MissingNode) -> DomainError {
    invalid(format!("workflow has no usable {} node", node.0))
}

/// every task gets its own seed: ComfyUI answers a repeated prompt from its
/// cache without generating anything.
fn seed(id: &PromptId) -> Result<u64, DomainError> {
    let uuid = uuid::Uuid::parse_str(&id.0).map_err(|e| invalid(e.to_string()))?;
    // kept below 2^52 so the ComfyUI web page can display it exactly
    Ok((uuid.as_u128() as u64) >> 12)
}

/// the workflow with the values of this task filled in.
fn fill(
    id: &PromptId,
    params: &Prepared,
    workflow: &Option<ExportApi>,
) -> Result<ExportApi, DomainError> {
    let InferenceArgs::Anima(args) = &params.args else {
        // only the anima (text to image) workflow is supported so far
        return Err(DomainError::NotImplemented);
    };
    if args.image_ref.is_some() {
        return Err(invalid("image_ref is not supported yet"));
    }
    let (width, height, steps) = (args.width, args.height, args.step.0);
    if width.0 <= 0 || height.0 <= 0 || steps <= 0 {
        return Err(invalid("width, height and step must be positive"));
    }
    let batch = u8::try_from(args.n.0)
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| invalid("n must be between 1 and 255"))?;

    let mut filled: ExportApi = match workflow {
        // ExportApi isn't Clone: round trip to get our own copy
        Some(w) => serde_json::from_value(serde_json::to_value(w)?)?,
        None => serde_json::from_str(DEFAULT_WORKFLOW)?,
    };
    if !params.checkpoint.is_empty() {
        filled.set_checkpoint(&params.checkpoint).map_err(missing)?;
    }
    filled
        .set_positive(&params.evaluated.finalized().0)
        .map_err(missing)?;
    filled.set_latent(width, height, batch).map_err(missing)?;
    filled.set_sampling(seed(id)?, steps).map_err(missing)?;
    Ok(filled)
}

fn is_queued(queue: &Value, id: &PromptId) -> Result<bool, DomainError> {
    let mut found = false;
    for key in ["queue_running", "queue_pending"] {
        let items = queue[key].as_array().ok_or_else(|| {
            DomainError::HttpConnectionFailed(format!("unexpected queue response: no {key}"))
        })?;
        // each item is [number, prompt_id, ...]
        found |= items.iter().any(|x| x[1].as_str() == Some(&id.0));
    }
    Ok(found)
}

fn finished_status(entry: &Value) -> PromptStatus {
    if entry["status"]["status_str"] == "success" {
        return PromptStatus::Succeeded;
    }
    let messages = entry["status"]["messages"].as_array();
    let reason = messages
        .into_iter()
        .flatten()
        .find_map(|m| match m[0].as_str()? {
            "execution_interrupted" => Some("interrupted".to_string()),
            "execution_error" => Some(format!(
                "{}: {}",
                m[1]["node_type"].as_str().unwrap_or("unknown node"),
                m[1]["exception_message"]
                    .as_str()
                    .unwrap_or("unknown error")
            )),
            _ => None,
        });
    PromptStatus::Failed(reason.unwrap_or_else(|| "unknown reason".into()))
}

#[async_trait::async_trait(?Send)]
impl DiffusionClient for ComfyUI {
    async fn submit(
        &self,
        id: &PromptId,
        params: &Prepared,
        workflow: &Option<ExportApi>,
    ) -> Result<(), DomainError> {
        let filled = fill(id, params, workflow)?;
        let body = json!({
            "prompt": filled.prompt(),
            "prompt_id": id,
            "client_id": CLIENT_ID,
        });
        let response = self
            .client
            .post(self.base_url.e("/prompt").0)
            .json(&body)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        let text = response.text().await.map_err(unreachable)?;
        if status == reqwest::StatusCode::BAD_REQUEST {
            return Err(invalid(format!("comfyui rejected the prompt: {text}")));
        }
        if !status.is_success() {
            return Err(DomainError::HttpConnectionFailed(format!(
                "comfyui answered {status}: {text}"
            )));
        }
        let accepted: Value = serde_json::from_str(&text)?;
        if accepted["prompt_id"].as_str() != Some(&id.0) {
            // without our id the result could never be found again
            return Err(invalid("comfyui ignored the prompt_id, update comfyui"));
        }
        Ok(())
    }

    async fn status(&self, id: &PromptId) -> Result<PromptStatus, DomainError> {
        // queue first, history second: a prompt finishing in between is then
        // still found in the history.
        if is_queued(&self.get("/queue").await?, id)? {
            return Ok(PromptStatus::Queued);
        }
        let history = self.get(&format!("/history/{id}")).await?;
        Ok(history
            .get(&id.0)
            .map_or(PromptStatus::Unknown, finished_status))
    }
}

#[cfg(test)]
mod tests {
    use pkg::{
        prompt::{base::Compiled, evaluated::Evaluated},
        types::unit::{Counter, Px},
    };

    use domain::storyboard::inference::T2I;

    use super::*;

    fn id() -> PromptId {
        PromptId(uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, b"task").to_string())
    }

    fn task(checkpoint: &str) -> Prepared {
        Prepared {
            wf_path: None,
            checkpoint: checkpoint.into(),
            evaluated: Evaluated::new(Compiled("original".into()))
                .refined(Compiled("refined".into())),
            args: InferenceArgs::Anima(T2I {
                height: Px(640),
                width: Px(480),
                n: Counter(2),
                step: Counter(4),
                image_ref: None,
            }),
        }
    }

    #[test]
    fn fills_the_default_workflow() -> Result<(), DomainError> {
        let filled = serde_json::to_value(fill(&id(), &task("model.safetensors"), &None)?)?;
        let node = |n: &str| filled["prompt"][n]["inputs"].clone();
        assert_eq!(node("1")["unet_name"], "model.safetensors");
        assert_eq!(node("4")["text"], "refined");
        assert_eq!(node("6")["width"], 480);
        assert_eq!(node("6")["height"], 640);
        assert_eq!(node("6")["batch_size"], 2);
        assert_eq!(node("8")["steps"], 4);
        assert_eq!(node("8")["seed"], seed(&id())?);
        // inputs we don't set survive
        assert_eq!(node("8")["sampler_name"], "res_multistep");
        Ok(())
    }

    #[test]
    fn empty_checkpoint_keeps_the_workflow_one() -> Result<(), DomainError> {
        let default: Value = serde_json::from_str(DEFAULT_WORKFLOW)?;
        let filled = serde_json::to_value(fill(&id(), &task(""), &None)?)?;
        assert_eq!(
            filled["prompt"]["1"]["inputs"]["unet_name"],
            default["prompt"]["1"]["inputs"]["unet_name"]
        );
        Ok(())
    }

    #[test]
    fn reads_the_failure_reason() {
        let entry = json!({"status": {"status_str": "error", "messages": [
            ["execution_start", {}],
            ["execution_error", {"node_type": "KSampler", "exception_message": "out of memory"}],
        ]}});
        assert_eq!(
            finished_status(&entry),
            PromptStatus::Failed("KSampler: out of memory".into())
        );
    }
}

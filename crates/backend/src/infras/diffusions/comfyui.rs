use domain::{
    errors::DomainError,
    storyboard::{
        inference::{InferenceArgs, I2V},
        prepared::Prepared,
    },
};
use pkg::{
    comfy::workflow::api::{MissingNode, PromptNodes},
    types::strings::URL,
};
use serde_json::{json, Value};

use crate::application::ports::clients::diffusions::{DiffusionClient, PromptId, PromptStatus};

/// used by tasks without a `wf_path`
const DEFAULT_WORKFLOW: &str =
    include_str!("../../../../../samples/inputs/jsons/infras/comfyui/workflows/t2i-anima.json");
const CLIENT_ID: &str = "worker-trusted";

/// The nodes of the built-in workflow: the file wraps them in `{ "meta", "nodes" }`.
fn default_workflow() -> Result<PromptNodes, DomainError> {
    let mut file: Value = serde_json::from_str(DEFAULT_WORKFLOW)?;
    Ok(serde_json::from_value(file["nodes"].take())?)
}
/// the largest image an i2v task may start from, like the largest upload
const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;

#[derive(Debug)]
pub struct ComfyUI {
    base_url: URL,
    client: reqwest::Client,
}

impl ComfyUI {
    pub fn new(client: reqwest::Client, base_url: URL) -> Self {
        let base_url = URL(base_url.0.trim_end_matches('/').into());
        Self { base_url, client }
    }

    /// Copies the image an i2v task starts from onto the server, where its `LoadImage` can
    /// read it. Returns the name it has there.
    async fn upload_image(&self, id: &PromptId, args: &I2V) -> Result<String, DomainError> {
        let source = args
            .image_ref
            .as_ref()
            .ok_or_else(|| invalid("i2v needs an image_ref"))?;
        let response = self
            .client
            .get(&source.0)
            .send()
            .await
            .map_err(|e| unreachable(e.without_url()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(invalid(format!("image_ref answered {status}")));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| unreachable(e.without_url()))?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(invalid(format!(
                "image_ref is {} bytes, the most is {MAX_IMAGE_BYTES}",
                bytes.len()
            )));
        }
        // named after the prompt: nothing else can have the same name
        let name = format!("plap-{id}.{}", image_extension(&source.0));
        let part = reqwest::multipart::Part::bytes(bytes.to_vec()).file_name(name.clone());
        let form = reqwest::multipart::Form::new()
            .part("image", part)
            .text("type", "input")
            .text("overwrite", "true");
        let response = self
            .client
            .post(self.base_url.e("/upload/image").0)
            .multipart(form)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        if status.is_client_error() {
            return Err(invalid(format!("comfyui refused the image: {status}")));
        }
        if !status.is_success() {
            return Err(DomainError::HttpConnectionFailed(format!(
                "comfyui answered {status} to the image"
            )));
        }
        let stored: Value = response.json().await.map_err(unreachable)?;
        // it may have been renamed; the answer says what it is called now
        let stored_name = stored["name"].as_str().unwrap_or(&name);
        Ok(match stored["subfolder"].as_str() {
            Some(folder) if !folder.is_empty() => format!("{folder}/{stored_name}"),
            _ => stored_name.to_string(),
        })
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

/// the workflow with the values of this task filled in. `image` is the name the input image
/// has on the server, for the tasks that start from one.
fn fill(
    id: &PromptId,
    params: &Prepared,
    workflow: &Option<PromptNodes>,
    image: Option<&str>,
) -> Result<PromptNodes, DomainError> {
    match &params.args {
        InferenceArgs::Anima(_) => fill_t2i(id, params, workflow),
        InferenceArgs::LTX(args) => {
            let template = i2v_template(params, workflow)?;
            let image = image.ok_or_else(|| invalid("i2v needs its input image"))?;
            fill_i2v(id, params, args, template, image)
        }
    }
}

fn fill_t2i(
    id: &PromptId,
    params: &Prepared,
    workflow: &Option<PromptNodes>,
) -> Result<PromptNodes, DomainError> {
    let InferenceArgs::Anima(args) = &params.args else {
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

    let mut filled: PromptNodes = match workflow {
        Some(w) => w.clone(),
        None => default_workflow()?,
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

/// what an i2v task is filled into: there is no default one, and no default checkpoint
fn i2v_template<'a>(
    params: &Prepared,
    workflow: &'a Option<PromptNodes>,
) -> Result<&'a PromptNodes, DomainError> {
    if params.checkpoint.is_empty() {
        return Err(invalid("i2v needs a checkpoint"));
    }
    workflow
        .as_ref()
        .ok_or_else(|| invalid("i2v needs a workflow"))
}

fn fill_i2v(
    id: &PromptId,
    params: &Prepared,
    args: &I2V,
    template: &PromptNodes,
    image: &str,
) -> Result<PromptNodes, DomainError> {
    if args.duration.0 <= 0 || args.fps.0 <= 0 {
        return Err(invalid("duration and fps must be positive"));
    }
    let mut filled = template.clone();
    filled
        .set_ltx_checkpoint(&params.checkpoint)
        .map_err(missing)?;
    filled.set_input_image(image).map_err(missing)?;
    filled
        .set_video_prompt(&params.evaluated.finalized().0)
        .map_err(missing)?;
    filled.set_duration(args.duration.0).map_err(missing)?;
    filled.set_frame_rate(args.fps.0).map_err(missing)?;
    filled.set_noise_seed(seed(id)?).map_err(missing)?;
    Ok(filled)
}

/// the extension of the file `url` points at, if it is one we know images by
fn image_extension(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        _ => "png",
    }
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

#[async_trait::async_trait]
impl DiffusionClient for ComfyUI {
    async fn submit(
        &self,
        id: &PromptId,
        params: &Prepared,
        workflow: &Option<PromptNodes>,
    ) -> Result<(), DomainError> {
        // what can be refused is refused before an image is moved
        if matches!(params.args, InferenceArgs::LTX(_)) {
            i2v_template(params, workflow)?;
        }
        let image = match &params.args {
            InferenceArgs::LTX(args) => Some(self.upload_image(id, args).await?),
            InferenceArgs::Anima(_) => None,
        };
        let filled = fill(id, params, workflow, image.as_deref())?;
        let body = json!({
            "prompt": filled,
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

    use domain::storyboard::inference::{I2V, T2I};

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
        let filled = serde_json::to_value(fill(&id(), &task("model.safetensors"), &None, None)?)?;
        let node = |n: &str| filled[n]["inputs"].clone();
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
        let default = serde_json::to_value(default_workflow()?)?;
        let filled = serde_json::to_value(fill(&id(), &task(""), &None, None)?)?;
        assert_eq!(
            filled["1"]["inputs"]["unet_name"],
            default["1"]["inputs"]["unet_name"]
        );
        Ok(())
    }

    const LTX_TEMPLATE: &str =
        include_str!("../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-ltx.json");

    fn i2v_task(checkpoint: &str) -> Prepared {
        Prepared {
            wf_path: None,
            checkpoint: checkpoint.into(),
            evaluated: Evaluated::new(Compiled("a dog runs".into())),
            args: InferenceArgs::LTX(I2V {
                duration: pkg::types::time::Second(6),
                fps: Counter(24),
                image_ref: Some(URL("https://bucket.example/a/photo.webp?sig=1".into())),
            }),
        }
    }

    /// the nodes of the LTX sample, which wraps them in `{ "meta", "nodes" }`
    fn ltx() -> Option<PromptNodes> {
        let mut file: Value = serde_json::from_str(LTX_TEMPLATE).expect("sample is json");
        Some(serde_json::from_value(file["nodes"].take()).expect("sample is a workflow"))
    }

    #[test]
    fn fills_the_i2v_template() -> Result<(), DomainError> {
        let task = i2v_task("mine.safetensors");
        let filled = serde_json::to_value(fill(&id(), &task, &ltx(), Some("plap-x.webp"))?)?;
        assert_eq!(filled["320:316"]["inputs"]["ckpt_name"], "mine.safetensors");
        assert_eq!(filled["269"]["inputs"]["image"], "plap-x.webp");
        assert_eq!(filled["320:319"]["inputs"]["value"], "a dog runs");
        assert_eq!(filled["320:301"]["inputs"]["value"], 6);
        assert_eq!(filled["320:300"]["inputs"]["value"], 24);
        assert_eq!(filled["320:276"]["inputs"]["noise_seed"], seed(&id())?);
        Ok(())
    }

    #[test]
    fn i2v_is_refused_without_what_it_cannot_do_without() {
        let refused = |task: &Prepared, wf: &Option<PromptNodes>, image: Option<&str>| {
            matches!(
                fill(&id(), task, wf, image),
                Err(DomainError::ValidationError(_))
            )
        };
        // no checkpoint: there is no default one
        assert!(refused(&i2v_task(""), &ltx(), Some("x.png")));
        // no workflow: there is no default one
        assert!(refused(&i2v_task("m.safetensors"), &None, Some("x.png")));
        // no image on the server
        assert!(refused(&i2v_task("m.safetensors"), &ltx(), None));
        // a t2i workflow has none of the nodes
        let t2i: Option<PromptNodes> = default_workflow().ok();
        assert!(refused(&i2v_task("m.safetensors"), &t2i, Some("x.png")));
    }

    #[test]
    fn images_keep_a_known_extension() {
        assert_eq!(image_extension("https://b/a/p.JPEG?x=1"), "jpg");
        assert_eq!(image_extension("https://b/a/p.webp#top"), "webp");
        assert_eq!(image_extension("https://b/a/p.png"), "png");
        // anything else is stored as a png name: ComfyUI sniffs the content
        assert_eq!(image_extension("https://b/a/p.exe"), "png");
        assert_eq!(image_extension("https://b/a/noextension"), "png");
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

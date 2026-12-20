use domain::{
    errors::DomainError,
    storyboard::{
        inference::{InferenceArgs, I2V},
        prepared::Prepared,
    },
};
use pkg::{
    comfy::workflow::{
        api::{MissingNode, PromptNodes},
        template::{SlotError, WorkflowFile},
    },
    types::strings::URL,
};
use serde_json::{json, Value};

use crate::application::ports::clients::diffusions::{DiffusionClient, PromptId, PromptStatus};

const CLIENT_ID: &str = "worker-trusted";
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

    /// Copies an input image of an i2v task onto the server, where its `LoadImage` can read
    /// it. It is called `stem` there, unless the server says otherwise; returns that name.
    async fn upload_image(&self, stem: &str, source: &URL) -> Result<String, DomainError> {
        let response = self
            .client
            .get(&source.0)
            .send()
            .await
            .map_err(|e| unreachable(e.without_url()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(invalid(format!("an input image answered {status}")));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| unreachable(e.without_url()))?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(invalid(format!(
                "an input image is {} bytes, the most is {MAX_IMAGE_BYTES}",
                bytes.len()
            )));
        }
        let name = format!("{stem}.{}", image_extension(&source.0));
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

fn slot_error(e: SlotError) -> DomainError {
    invalid(e.to_string())
}

/// The workflow's nodes with the task's models in their slots, once the task fits the workflow.
/// Nothing else of the workflow is changed: every other model stays the one it names.
fn with_models(params: &Prepared, workflow: &WorkflowFile) -> Result<PromptNodes, DomainError> {
    let mut filled = workflow.clone();
    filled.set_models(&params.models).map_err(slot_error)?;
    match &params.args {
        InferenceArgs::Anima(args) => filled.set_loras(&args.loras).map_err(slot_error)?,
        InferenceArgs::LTX(args) => filled
            .meta
            .check_last_frame(args.last_image_ref.is_some())
            .map_err(slot_error)?,
    }
    Ok(filled.nodes)
}

/// the names the input images of a task have on the server
#[derive(Debug, Default)]
struct Images {
    first: Option<String>,
    last: Option<String>,
}

/// the workflow with the values of this task filled in. `images` are those of the tasks that
/// start from one.
fn fill(
    id: &PromptId,
    params: &Prepared,
    workflow: &WorkflowFile,
    images: &Images,
) -> Result<PromptNodes, DomainError> {
    let nodes = with_models(params, workflow)?;
    match &params.args {
        InferenceArgs::Anima(_) => fill_t2i(id, params, nodes),
        InferenceArgs::LTX(args) => {
            let last_frame = workflow.meta.last_frame.as_deref();
            fill_i2v(id, params, args, nodes, images, last_frame)
        }
    }
}

fn fill_t2i(
    id: &PromptId,
    params: &Prepared,
    mut filled: PromptNodes,
) -> Result<PromptNodes, DomainError> {
    let InferenceArgs::Anima(args) = &params.args else {
        return Err(DomainError::NotImplemented);
    };
    let (width, height, steps) = (args.width, args.height, args.step.0);
    if width.0 <= 0 || height.0 <= 0 || steps <= 0 {
        return Err(invalid("width, height and step must be positive"));
    }
    let batch = u8::try_from(args.n.0)
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| invalid("n must be between 1 and 255"))?;
    filled.set_positive(&params.to_submit()).map_err(missing)?;
    filled.set_latent(width, height, batch).map_err(missing)?;
    filled.set_sampling(seed(id)?, steps).map_err(missing)?;
    // named after the proof of whose it is, when the api gave one. A workflow with a saver we
    // don't know still runs: its images are then the worker's own
    if let Some(stem) = &params.output_stem {
        if let Err(e) = filled.set_image_file_stem(stem) {
            tracing::warn!("images keep their own names: the workflow has no {}", e.0);
        }
    }
    Ok(filled)
}

fn fill_i2v(
    id: &PromptId,
    params: &Prepared,
    args: &I2V,
    mut filled: PromptNodes,
    images: &Images,
    last_frame: Option<&str>,
) -> Result<PromptNodes, DomainError> {
    if args.duration.0 <= 0 || args.fps.0 <= 0 {
        return Err(invalid("duration and fps must be positive"));
    }
    let first = images
        .first
        .as_deref()
        .ok_or_else(|| invalid("i2v needs its input image"))?;
    filled.set_input_image(first, last_frame).map_err(missing)?;
    if let Some(title) = last_frame {
        if args.last_image_ref.is_some() {
            let last = images
                .last
                .as_deref()
                .ok_or_else(|| invalid("i2v needs its last image"))?;
            filled.set_last_frame(title, last).map_err(missing)?;
        } else {
            filled.remove_node(title).map_err(slot_error)?;
        }
    }
    filled
        .set_video_prompt(&params.to_submit())
        .map_err(missing)?;
    filled.set_duration(args.duration.0).map_err(missing)?;
    filled.set_frame_rate(args.fps.0).map_err(missing)?;
    filled.set_noise_seed(seed(id)?).map_err(missing)?;
    if let Some(megapixels) = args.checked_megapixels()? {
        filled.set_megapixels(megapixels);
    }
    // the file is named after the proof of whose it is, when the api gave one
    if let Some(stem) = &params.output_stem {
        filled.set_video_file_stem(stem).map_err(missing)?;
    }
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
        workflow: &WorkflowFile,
    ) -> Result<(), DomainError> {
        // what can be refused is refused before an image is moved
        with_models(params, workflow)?;
        let mut images = Images::default();
        if let InferenceArgs::LTX(args) = &params.args {
            let source = args
                .image_ref
                .as_ref()
                .ok_or_else(|| invalid("i2v needs an image_ref"))?;
            // named after the prompt: nothing else can have the same name
            let stem = format!("plap-{id}");
            images.first = Some(self.upload_image(&stem, source).await?);
            if let Some(source) = &args.last_image_ref {
                let stem = format!("plap-{id}-last");
                images.last = Some(self.upload_image(&stem, source).await?);
            }
        }
        let filled = fill(id, params, workflow, &images)?;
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

    use domain::storyboard::inference::T2I;

    use super::*;

    fn id() -> PromptId {
        PromptId(uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, b"task").to_string())
    }

    const T2I_SAMPLE: &str =
        include_str!("../../../../../samples/inputs/jsons/infras/comfyui/workflows/t2i-anima.json");
    const LTX_SAMPLE: &str =
        include_str!("../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-ltx.json");
    const FLF_SAMPLE: &str = include_str!(
        "../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-minimax-flf.json"
    );
    const FLF_UPSCALE_SAMPLE: &str = include_str!(
        "../../../../../samples/inputs/jsons/infras/comfyui/workflows/i2v-minimax-flf-upscale.json"
    );

    fn workflow(sample: &str) -> WorkflowFile {
        serde_json::from_str(sample).expect("sample is a workflow file")
    }

    /// `slot` picks `file`, unless `file` is empty
    fn picked(slot: &str, file: &str) -> std::collections::BTreeMap<String, String> {
        let mut picked = std::collections::BTreeMap::new();
        if !file.is_empty() {
            picked.insert(slot.to_string(), file.to_string());
        }
        picked
    }

    fn task(model: &str) -> Prepared {
        Prepared {
            output_stem: None,
            workflow: None,
            models: picked("image", model),
            evaluated: Evaluated::new(Compiled("original".into()))
                .refined(Compiled("refined".into())),
            keyword: Default::default(),
            draft_id: None,
            args: InferenceArgs::Anima(T2I {
                height: Px(640),
                width: Px(480),
                n: Counter(2),
                step: Counter(4),
                loras: Vec::new(),
            }),
        }
    }

    #[test]
    fn fills_the_t2i_workflow() -> Result<(), DomainError> {
        let t2i = workflow(T2I_SAMPLE);
        let filled = serde_json::to_value(fill(
            &id(),
            &task("model.safetensors"),
            &t2i,
            &Images::default(),
        )?)?;
        let node = |n: &str| filled[n]["inputs"].clone();
        assert_eq!(node("1")["unet_name"], "model.safetensors");
        assert_eq!(node("4")["text"], "refined");
        assert_eq!(node("6")["width"], 480);
        assert_eq!(node("6")["height"], 640);
        assert_eq!(node("6")["batch_size"], 2);
        assert_eq!(node("8")["steps"], 4);
        assert_eq!(node("8")["seed"], seed(&id())?);
        // inputs we don't set survive, other models too
        assert_eq!(node("8")["sampler_name"], "res_multistep");
        let template = serde_json::to_value(&t2i.nodes)?;
        assert_eq!(node("2")["clip_name"], template["2"]["inputs"]["clip_name"]);
        Ok(())
    }

    #[test]
    fn the_keyword_follows_the_prompt() -> Result<(), DomainError> {
        let mut t2i = task("model.safetensors");
        t2i.keyword = Compiled("trigger word".into());
        let filled = fill(&id(), &t2i, &workflow(T2I_SAMPLE), &Images::default())?;
        let filled = serde_json::to_value(filled)?;
        assert_eq!(filled["4"]["inputs"]["text"], "refined\ntrigger word");
        let mut i2v = i2v_task("mine.safetensors");
        i2v.keyword = Compiled("trigger word".into());
        let images = uploaded(Some("a.png"), None);
        let filled = fill(&id(), &i2v, &workflow(LTX_SAMPLE), &images)?;
        let filled = serde_json::to_value(filled)?;
        assert_eq!(
            filled["320:319"]["inputs"]["value"],
            "a dog runs\ntrigger word"
        );
        Ok(())
    }

    #[test]
    fn images_are_saved_under_the_proof() -> Result<(), DomainError> {
        let mut t2i = task("model.safetensors");
        t2i.output_stem = Some("alice-1-abc.alice-2".into());
        let filled = fill(&id(), &t2i, &workflow(T2I_SAMPLE), &Images::default())?;
        let filled = serde_json::to_value(filled)?;
        assert_eq!(
            filled["27"]["inputs"]["filename"],
            "alice-1-abc.alice-2_00001_"
        );
        Ok(())
    }

    #[test]
    fn a_model_slot_without_a_pick_is_refused() {
        let result = fill(&id(), &task(""), &workflow(T2I_SAMPLE), &Images::default());
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    fn i2v_task(model: &str) -> Prepared {
        Prepared {
            output_stem: None,
            workflow: None,
            models: picked("video", model),
            evaluated: Evaluated::new(Compiled("a dog runs".into())),
            keyword: Default::default(),
            draft_id: None,
            args: InferenceArgs::LTX(I2V {
                duration: pkg::types::time::Second(6),
                fps: Counter(24),
                image_ref: Some(URL("https://bucket.example/a/photo.webp?sig=1".into())),
                last_image_ref: None,
                megapixels: None,
            }),
        }
    }

    fn uploaded(first: Option<&str>, last: Option<&str>) -> Images {
        Images {
            first: first.map(str::to_string),
            last: last.map(str::to_string),
        }
    }

    fn with_last_image(mut task: Prepared) -> Prepared {
        if let InferenceArgs::LTX(args) = &mut task.args {
            args.last_image_ref = Some(URL("https://bucket.example/a/end.png".into()));
        }
        task
    }

    #[test]
    fn each_image_goes_into_its_own_node() -> Result<(), DomainError> {
        let task = with_last_image(i2v_task("mine.safetensors"));
        let images = uploaded(Some("start.webp"), Some("end.png"));
        let filled = serde_json::to_value(fill(&id(), &task, &workflow(FLF_SAMPLE), &images)?)?;
        assert_eq!(filled["114"]["inputs"]["image"], "start.webp");
        assert_eq!(filled["115"]["inputs"]["image"], "end.png");
        Ok(())
    }

    #[test]
    fn without_a_last_image_its_node_is_removed() -> Result<(), DomainError> {
        let task = i2v_task("mine.safetensors");
        let images = uploaded(Some("start.webp"), None);
        for sample in [FLF_SAMPLE, FLF_UPSCALE_SAMPLE] {
            let filled = serde_json::to_value(fill(&id(), &task, &workflow(sample), &images)?)?;
            assert!(filled.get("115").is_none());
            assert!(filled["105:104"]["inputs"].get("last_frame").is_none());
            assert_eq!(
                filled["105:104"]["inputs"]["first_frame"],
                json!(["114", 0])
            );
            assert_eq!(filled["114"]["inputs"]["image"], "start.webp");
        }
        Ok(())
    }

    #[test]
    fn a_last_image_is_refused_by_a_workflow_that_cannot_end_on_one() {
        let images = uploaded(Some("a.png"), Some("b.png"));
        let task = with_last_image(i2v_task("m.safetensors"));
        assert!(fill(&id(), &task, &workflow(LTX_SAMPLE), &images).is_err());
    }

    #[test]
    fn fills_the_i2v_workflow() -> Result<(), DomainError> {
        let task = i2v_task("mine.safetensors");
        let ltx = workflow(LTX_SAMPLE);
        let filled = serde_json::to_value(fill(
            &id(),
            &task,
            &ltx,
            &uploaded(Some("plap-x.webp"), None),
        )?)?;
        for slot_node in ["320:316", "320:279", "320:317"] {
            assert_eq!(filled[slot_node]["inputs"]["ckpt_name"], "mine.safetensors");
        }
        assert_eq!(filled["269"]["inputs"]["image"], "plap-x.webp");
        assert_eq!(filled["320:319"]["inputs"]["value"], "a dog runs");
        assert_eq!(filled["320:301"]["inputs"]["value"], 6);
        assert_eq!(filled["320:300"]["inputs"]["value"], 24);
        assert_eq!(filled["320:276"]["inputs"]["noise_seed"], seed(&id())?);
        // a model outside the slot is the workflow's own
        let template = serde_json::to_value(&ltx.nodes)?;
        assert_eq!(
            filled["320:311"]["inputs"]["model_name"],
            template["320:311"]["inputs"]["model_name"]
        );
        Ok(())
    }

    #[test]
    fn i2v_is_refused_without_what_it_cannot_do_without() {
        let refused = |task: &Prepared, wf: &WorkflowFile, image: Option<&str>| {
            matches!(
                fill(&id(), task, wf, &uploaded(image, None)),
                Err(DomainError::ValidationError(_))
            )
        };
        let ltx = workflow(LTX_SAMPLE);
        // no model picked for its slot
        assert!(refused(&i2v_task(""), &ltx, Some("x.png")));
        // no image on the server
        assert!(refused(&i2v_task("m.safetensors"), &ltx, None));
        // a t2i workflow has no `video` slot
        assert!(refused(
            &i2v_task("m.safetensors"),
            &workflow(T2I_SAMPLE),
            Some("x.png")
        ));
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

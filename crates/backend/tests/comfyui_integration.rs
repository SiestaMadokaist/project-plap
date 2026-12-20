//! Live test of the `ComfyUI` adapter through its public trait. Not run by
//! `cargo test` on its own: start ComfyUI, then
//! `COMFYUI_URL=http://127.0.0.1:8188 cargo test -p backend --test comfyui_integration -- --ignored`
//! `COMFYUI_CHECKPOINT` picks an installed diffusion model; without it, the sample's own.

use std::time::Duration;

use backend::{
    application::ports::clients::diffusions::{DiffusionClient, PromptId, PromptStatus},
    infras::diffusions::comfyui::ComfyUI,
};
use domain::storyboard::{
    inference::{InferenceArgs, T2I},
    prepared::Prepared,
};
use pkg::{
    comfy::workflow::template::{Loader, ModelSlot, WorkflowFile, WorkflowMeta},
    prompt::{base::Compiled, evaluated::Evaluated},
    types::{
        strings::URL,
        unit::{Counter, Px},
    },
};

/// the sample workflow, saving into ComfyUI's temp folder instead of its outputs, with its
/// diffusion model as the one model slot
fn preview_workflow() -> WorkflowFile {
    let text = include_str!("../../../samples/inputs/jsons/infras/comfyui/workflow-api.json");
    let mut export: serde_json::Value = serde_json::from_str(text).expect("sample is json");
    // the sample is an export: the template is only its nodes
    let mut value = export["prompt"].take();
    value["27"] = serde_json::json!({
        "class_type": "PreviewImage",
        "inputs": { "images": ["9", 0] },
        "_meta": { "title": "preview" }
    });
    WorkflowFile {
        meta: WorkflowMeta {
            label: "preview".into(),
            loras: None,
            last_frame: None,
            models: vec![ModelSlot {
                slot: "image".into(),
                titles: vec!["Load Diffusion Model".into()],
                loader: Loader::Unet,
                family: "any".into(),
            }],
        },
        nodes: serde_json::from_value(value).expect("sample is a workflow"),
    }
}

/// the model the sample loads, unless `COMFYUI_CHECKPOINT` names another
fn model(workflow: &WorkflowFile) -> String {
    std::env::var("COMFYUI_CHECKPOINT").unwrap_or_else(|_| {
        let nodes = serde_json::to_value(&workflow.nodes).expect("nodes are json");
        nodes["1"]["inputs"]["unet_name"]
            .as_str()
            .expect("the sample loads a model")
            .to_string()
    })
}

async fn finish(client: &ComfyUI, id: &PromptId) -> PromptStatus {
    for _ in 0..600 {
        match client.status(id).await.expect("comfyui is reachable") {
            PromptStatus::Queued => tokio::time::sleep(Duration::from_secs(1)).await,
            status => return status,
        }
    }
    panic!("prompt {id} did not finish");
}

#[ignore = "requires a live ComfyUI server at COMFYUI_URL"]
#[tokio::test]
async fn submits_and_tracks_prompts() {
    let url = std::env::var("COMFYUI_URL").expect("COMFYUI_URL must be set");
    let client = ComfyUI::new(reqwest::Client::new(), URL(url));
    let workflow = preview_workflow();
    let mut task = Prepared {
        output_stem: None,
        workflow: None,
        models: [("image".to_string(), model(&workflow))].into(),
        evaluated: Evaluated::new(Compiled("1girl, playing piano".into())),
        keyword: Default::default(),
        draft_id: None,
        args: InferenceArgs::Anima(T2I {
            height: Px(512),
            width: Px(512),
            n: Counter(1),
            step: Counter(2),
            loras: Vec::new(),
        }),
    };
    let new_id = || PromptId(uuid::Uuid::new_v4().to_string());
    let (first, second) = (new_id(), new_id());
    assert_eq!(
        client.status(&first).await.expect("reachable"),
        PromptStatus::Unknown
    );
    client
        .submit(&first, &task, &workflow)
        .await
        .expect("accepted");
    client
        .submit(&second, &task, &workflow)
        .await
        .expect("accepted");
    // asked in reverse order: each id finds its own result
    assert_eq!(finish(&client, &second).await, PromptStatus::Succeeded);
    assert_eq!(finish(&client, &first).await, PromptStatus::Succeeded);

    task.models = [(
        "image".to_string(),
        "does-not-exist.safetensors".to_string(),
    )]
    .into();
    let rejected = client.submit(&new_id(), &task, &workflow).await;
    assert!(rejected.is_err(), "{rejected:?}");
}

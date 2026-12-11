//! A workflow template as kept in storage: the ComfyUI API export, and what the backend needs
//! to know to fill it.
//!
//! ```json
//! { "meta": { "label": "LTX 2.3 I2V",
//!             "models": [{ "slot": "video", "titles": ["Load Checkpoint"],
//!                          "loader": "checkpoint", "family": "ltx" }] },
//!   "nodes": { "...": "the export, unchanged" } }
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::comfy::workflow::api::{nodes::ApiNode, PromptNodes};

/// How a node loads a model, which decides the input the file name goes in.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    /// "Load Checkpoint" and the like: `ckpt_name`
    Checkpoint,
    /// "Load Diffusion Model": `unet_name`
    Unet,
}

impl Loader {
    pub fn field(self) -> &'static str {
        match self {
            Loader::Checkpoint => "ckpt_name",
            Loader::Unet => "unet_name",
        }
    }
}

impl std::fmt::Display for Loader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Loader::Checkpoint => "checkpoint",
            Loader::Unet => "unet",
        })
    }
}

/// A model the user picks: one file, put into every node titled in `titles`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct ModelSlot {
    /// the name a choice is given under
    pub slot: String,
    /// the nodes that load it (an LTX checkpoint is read by three)
    pub titles: Vec<String>,
    pub loader: Loader,
    /// which models fit: compared with the family of the user's models
    pub family: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct WorkflowMeta {
    pub label: String,
    #[serde(default)]
    pub models: Vec<ModelSlot>,
}

/// A bare export (no `meta`) is refused rather than taken for a graph.
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct WorkflowFile {
    pub meta: WorkflowMeta,
    pub nodes: PromptNodes,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SlotError {
    #[error("no model was picked for `{0}`")]
    NotPicked(String),
    #[error("`{0}` is not a model slot of this workflow")]
    UnknownSlot(String),
    #[error("the workflow has no node titled `{0}`")]
    NoNode(String),
    #[error("the workflow has more than one node titled `{0}`")]
    SameTitle(String),
    #[error("the node titled `{title}` has no `{field}` to put a model in")]
    NoField { title: String, field: &'static str },
    #[error("the node titled `{0}` could not be read back: {1}")]
    Broken(String, String),
}

fn title_of(node: &ApiNode) -> Option<String> {
    let value = serde_json::to_value(node).ok()?;
    value["_meta"]["title"].as_str().map(str::to_string)
}

impl PromptNodes {
    /// Puts `file` into every node of `slot`, in the input its loader reads.
    pub fn set_model(&mut self, slot: &ModelSlot, file: &str) -> Result<(), SlotError> {
        let field = slot.loader.field();
        for title in &slot.titles {
            let ids: Vec<String> = self
                .nodes()
                .filter(|(_, node)| title_of(node).as_deref() == Some(title.as_str()))
                .map(|(id, _)| id.clone())
                .collect();
            let id = match ids.as_slice() {
                [id] => id,
                [] => return Err(SlotError::NoNode(title.clone())),
                _ => return Err(SlotError::SameTitle(title.clone())),
            };
            let node = self.node_mut(id).expect("found above");
            let broken = |e: serde_json::Error| SlotError::Broken(title.clone(), e.to_string());
            let mut value = serde_json::to_value(&*node).map_err(broken)?;
            let Some(input) = value["inputs"]
                .get_mut(field)
                .filter(|input| input.is_string())
            else {
                return Err(SlotError::NoField {
                    title: title.clone(),
                    field,
                });
            };
            *input = file.into();
            *node = serde_json::from_value(value).map_err(broken)?;
        }
        Ok(())
    }
}

impl WorkflowFile {
    /// Puts each picked model into its slot. Every slot needs a pick, and a pick needs a slot.
    pub fn set_models(&mut self, picked: &BTreeMap<String, String>) -> Result<(), SlotError> {
        if let Some(unknown) = picked
            .keys()
            .find(|name| !self.meta.models.iter().any(|slot| &slot.slot == *name))
        {
            return Err(SlotError::UnknownSlot(unknown.clone()));
        }
        for slot in &self.meta.models {
            let file = picked
                .get(&slot.slot)
                .ok_or_else(|| SlotError::NotPicked(slot.slot.clone()))?;
            self.nodes.set_model(slot, file)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> WorkflowFile {
        let path = format!(
            "{}/../../samples/inputs/jsons/infras/comfyui/workflows/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn picked(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(slot, file)| (slot.to_string(), file.to_string()))
            .collect()
    }

    fn inputs(file: &WorkflowFile, id: &str) -> serde_json::Value {
        serde_json::to_value(&file.nodes).unwrap()[id]["inputs"].clone()
    }

    #[test]
    fn every_sample_is_a_workflow_file() {
        for name in ["t2i-anima.json", "i2v-ltx.json", "i2v-minimax.json"] {
            let file = sample(name);
            assert_eq!(file.meta.models.len(), 1, "{name}");
        }
    }

    #[test]
    fn a_checkpoint_goes_into_every_node_of_its_slot_and_nothing_else_changes() {
        let mut file = sample("i2v-ltx.json");
        let before = serde_json::to_value(&file.nodes).unwrap();
        file.set_models(&picked(&[("video", "mine.safetensors")]))
            .unwrap();
        for id in ["320:316", "320:279", "320:317"] {
            assert_eq!(inputs(&file, id)["ckpt_name"], "mine.safetensors", "{id}");
        }
        // the text encoder node is in the slot, but only its checkpoint is the user's
        assert_eq!(
            inputs(&file, "320:317")["text_encoder"],
            before["320:317"]["inputs"]["text_encoder"]
        );
        let mut after = serde_json::to_value(&file.nodes).unwrap();
        for id in ["320:316", "320:279", "320:317"] {
            after[id]["inputs"]["ckpt_name"] = before[id]["inputs"]["ckpt_name"].clone();
        }
        assert_eq!(after, before);
    }

    #[test]
    fn a_diffusion_model_goes_into_unet_name() {
        let mut file = sample("i2v-minimax.json");
        file.set_models(&picked(&[("video", "mine.safetensors")]))
            .unwrap();
        assert_eq!(inputs(&file, "105:6")["unet_name"], "mine.safetensors");
    }

    #[test]
    fn every_slot_needs_a_pick_and_every_pick_a_slot() {
        let mut file = sample("t2i-anima.json");
        assert_eq!(
            file.set_models(&picked(&[])),
            Err(SlotError::NotPicked("image".into()))
        );
        assert_eq!(
            file.set_models(&picked(&[("image", "a"), ("video", "b")])),
            Err(SlotError::UnknownSlot("video".into()))
        );
    }

    #[test]
    fn a_slot_must_point_at_one_node_that_loads_that_way() {
        let mut file = sample("i2v-minimax.json");
        let slot = |title: &str, loader| ModelSlot {
            slot: "x".into(),
            titles: vec![title.into()],
            loader,
            family: "f".into(),
        };
        let cases = [
            (
                slot("Nothing", Loader::Unet),
                SlotError::NoNode("Nothing".into()),
            ),
            (
                slot("Load VAE", Loader::Unet),
                SlotError::SameTitle("Load VAE".into()),
            ),
            (
                slot("Load Diffusion Model", Loader::Checkpoint),
                SlotError::NoField {
                    title: "Load Diffusion Model".into(),
                    field: "ckpt_name",
                },
            ),
        ];
        for (slot, expected) in cases {
            assert_eq!(file.nodes.set_model(&slot, "m"), Err(expected));
        }
    }

    #[test]
    fn a_bare_export_is_not_a_workflow_file() {
        let bare = serde_json::json!({"1": {"class_type": "KSampler", "inputs": {}, "_meta": {"title": "K"}}});
        assert!(serde_json::from_value::<WorkflowFile>(bare).is_err());
    }
}

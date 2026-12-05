use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{
    comfy::workflow::{
        api::nodes::{
            ApiNode,
            Known::{ClipText, KSampler, SD3Latent, UnetLoader},
        },
        info::ExtraData,
    },
    types::unit::Px,
};

pub mod inputs;
pub mod nodes;

/// The workflow has no node (of the expected type) to put a value into.
#[derive(Debug, PartialEq, Eq)]
pub struct MissingNode(pub &'static str);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ExportApi {
    client_id: String,
    prompt: HashMap<String, ApiNode>,
    extra_data: ExtraData,
}

impl ExportApi {
    /// the node graph, as `POST /prompt` expects it.
    pub fn prompt(&self) -> &HashMap<String, ApiNode> {
        &self.prompt
    }

    fn sampler(&mut self) -> Result<&mut inputs::KSampler, MissingNode> {
        self.prompt
            .values_mut()
            .find_map(|v| match v {
                ApiNode::Known(KSampler(node)) => Some(&mut node.inputs),
                _ => None,
            })
            .ok_or(MissingNode("KSampler"))
    }

    /// sets the text node feeding the sampler's `positive` input, so that a
    /// negative prompt node is never overwritten by mistake.
    pub fn set_positive(&mut self, text: &str) -> Result<(), MissingNode> {
        let id = self.sampler()?.positive.0.clone();
        let Some(ApiNode::Known(ClipText(node))) = self.prompt.get_mut(&id) else {
            return Err(MissingNode("CLIPTextEncode"));
        };
        node.inputs.text = text.into();
        Ok(())
    }

    pub fn set_sampling(&mut self, seed: u64, steps: i32) -> Result<(), MissingNode> {
        let sampler = self.sampler()?;
        sampler.seed = seed;
        sampler.steps = steps;
        Ok(())
    }

    pub fn set_latent(&mut self, width: Px, height: Px, batch_size: u8) -> Result<(), MissingNode> {
        let Some(ApiNode::Known(SD3Latent(node))) = self
            .prompt
            .values_mut()
            .find(|v| matches!(v, ApiNode::Known(SD3Latent(_))))
        else {
            return Err(MissingNode("EmptySD3LatentImage"));
        };
        node.inputs.width = width;
        node.inputs.height = height;
        node.inputs.batch_size = batch_size;
        Ok(())
    }

    pub fn set_checkpoint(&mut self, v: &str) -> Result<(), MissingNode> {
        let Some(ApiNode::Known(UnetLoader(node))) = self
            .prompt
            .values_mut()
            .find(|v| matches!(v, ApiNode::Known(UnetLoader(_))))
        else {
            return Err(MissingNode("UNETLoader"));
        };
        node.inputs.unet_name = v.into();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{comfy::workflow::api::ExportApi, utils::testhelper};

    #[test]
    fn shape_test() -> Result<(), testhelper::Error> {
        let data: ExportApi = testhelper::read_json(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../samples/inputs/jsons/infras/comfyui/workflow-api.json"
        ))?;
        assert_eq!(data.prompt.len(), 10);
        Ok(())
    }
}

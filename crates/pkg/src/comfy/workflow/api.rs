use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{
    comfy::workflow::{
        api::nodes::{
            ApiNode,
            Known::{
                ClipText, ImageScale, KSampler, LoadImage, PrimitiveInt, PrimitiveString,
                RandomNoise, SD3Latent, SaveVideo,
            },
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
type PromptMap = HashMap<String, ApiNode>;

/// The node graph `POST /prompt` takes as its `prompt`: what a workflow template is stored
/// as, and what is sent to ComfyUI once the values of a task are filled in.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PromptNodes(PromptMap);

/// What ComfyUI keeps of a generated image in its EXIF: the prompt nodes, along with the
/// editor workflow in `extra_data`.
///
/// It is only ever read from images, never sent to ComfyUI. `into_prompt` takes the part
/// that can be: the nodes.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ExifExport {
    client_id: String,
    prompt: PromptNodes,
    extra_data: ExtraData,
}

impl ExifExport {
    pub fn prompt(&self) -> &PromptNodes {
        &self.prompt
    }

    pub fn into_prompt(self) -> PromptNodes {
        self.prompt
    }
}

impl PromptNodes {
    pub fn nodes(&self) -> impl Iterator<Item = (&String, &ApiNode)> {
        self.0.iter()
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut ApiNode> {
        self.0.get_mut(id)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn sampler(&mut self) -> Result<&mut inputs::KSampler, MissingNode> {
        self.0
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
        let Some(ApiNode::Known(ClipText(node))) = self.0.get_mut(&id) else {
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
            .0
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

    /// The nodes of an i2v (LTX) template the values of a task go into are found by
    /// their title in the editor, so that the node ids can change with the template.
    pub const PROMPT_TITLE: &'static str = "Prompt";
    pub const DURATION_TITLE: &'static str = "Duration";
    pub const FRAME_RATE_TITLE: &'static str = "Frame Rate";

    /// The image the video starts from. `name` is a file in ComfyUI's input folder;
    /// `last_frame` is the title of the node of the image it ends on, which is not this one.
    pub fn set_input_image(
        &mut self,
        name: &str,
        last_frame: Option<&str>,
    ) -> Result<(), MissingNode> {
        let Some(ApiNode::Known(LoadImage(node))) = self.0.values_mut().find(
            |v| matches!(v, ApiNode::Known(LoadImage(n)) if Some(n.meta.title()) != last_frame),
        ) else {
            return Err(MissingNode("LoadImage"));
        };
        node.inputs.image = name.into();
        Ok(())
    }

    /// the image the video ends on, in the `LoadImage` titled `title`
    pub fn set_last_frame(&mut self, title: &str, name: &str) -> Result<(), MissingNode> {
        let Some(ApiNode::Known(LoadImage(node))) = self
            .0
            .values_mut()
            .find(|v| matches!(v, ApiNode::Known(LoadImage(n)) if n.meta.title() == title))
        else {
            return Err(MissingNode("LoadImage of the last frame"));
        };
        node.inputs.image = name.into();
        Ok(())
    }

    pub fn set_video_prompt(&mut self, text: &str) -> Result<(), MissingNode> {
        let Some(ApiNode::Known(PrimitiveString(node))) = self.0.values_mut().find(
            |v| matches!(v, ApiNode::Known(PrimitiveString(n)) if n.meta.title() == Self::PROMPT_TITLE),
        ) else {
            return Err(MissingNode("PrimitiveStringMultiline titled \"Prompt\""));
        };
        node.inputs.value = text.into();
        Ok(())
    }

    pub fn set_duration(&mut self, seconds: i64) -> Result<(), MissingNode> {
        self.set_titled_int(
            Self::DURATION_TITLE,
            seconds,
            "PrimitiveInt titled \"Duration\"",
        )
    }

    pub fn set_frame_rate(&mut self, fps: i32) -> Result<(), MissingNode> {
        self.set_titled_int(
            Self::FRAME_RATE_TITLE,
            fps.into(),
            "PrimitiveInt titled \"Frame Rate\"",
        )
    }

    fn set_titled_int(
        &mut self,
        title: &str,
        value: i64,
        missing: &'static str,
    ) -> Result<(), MissingNode> {
        let Some(ApiNode::Known(PrimitiveInt(node))) = self
            .0
            .values_mut()
            .find(|v| matches!(v, ApiNode::Known(PrimitiveInt(n)) if n.meta.title() == title))
        else {
            return Err(MissingNode(missing));
        };
        node.inputs.value = value.into();
        Ok(())
    }

    /// The size of the video, in megapixels of the scaled input image. A template that doesn't
    /// scale its image that way (LTX) is left as it is.
    pub fn set_megapixels(&mut self, megapixels: f64) {
        for node in self.0.values_mut() {
            if let ApiNode::Known(ImageScale(n)) = node {
                n.inputs.megapixels = megapixels.into();
            }
        }
    }

    /// Has the template save its video as `<stem>_<counter>_.<extension>`, in the folder it
    /// already saves to: `video/LTX_2.3_i2v` becomes `video/<stem>`.
    pub fn set_video_file_stem(&mut self, stem: &str) -> Result<(), MissingNode> {
        let mut found = false;
        for node in self.0.values_mut() {
            if let ApiNode::Known(SaveVideo(n)) = node {
                let folder = n
                    .inputs
                    .filename_prefix
                    .rsplit_once('/')
                    .map(|(dir, _)| dir);
                n.inputs.filename_prefix = match folder {
                    Some(dir) => format!("{dir}/{stem}"),
                    None => stem.to_string(),
                };
                found = true;
            }
        }
        found.then_some(()).ok_or(MissingNode("SaveVideo"))
    }

    /// Has the template save its images under `stem`, with a counter like ComfyUI's own:
    /// `SaveImage` keeps its folder and adds the counter itself, "Image Saver Simple" has to be
    /// given it.
    pub fn set_image_file_stem(&mut self, stem: &str) -> Result<(), MissingNode> {
        const MISSING: MissingNode = MissingNode("SaveImage or Image Saver Simple");
        let mut nodes = serde_json::to_value(&*self).map_err(|_| MISSING)?;
        let mut found = false;
        for node in nodes.as_object_mut().ok_or(MISSING)?.values_mut() {
            let (input, value) = match node["class_type"].as_str() {
                Some("SaveImage") => {
                    let prefix = node["inputs"]["filename_prefix"]
                        .as_str()
                        .unwrap_or_default();
                    let value = match prefix.rsplit_once('/') {
                        Some((folder, _)) => format!("{folder}/{stem}"),
                        None => stem.to_string(),
                    };
                    ("filename_prefix", value)
                }
                Some("Image Saver Simple") => ("filename", format!("{stem}_00001_")),
                _ => continue,
            };
            node["inputs"][input] = value.into();
            found = true;
        }
        if !found {
            return Err(MISSING);
        }
        *self = serde_json::from_value(nodes).map_err(|_| MISSING)?;
        Ok(())
    }

    /// every sampling stage gets the same noise seed
    pub fn set_noise_seed(&mut self, seed: u64) -> Result<(), MissingNode> {
        let mut found = false;
        for node in self.0.values_mut() {
            if let ApiNode::Known(RandomNoise(n)) = node {
                n.inputs.noise_seed = seed;
                found = true;
            }
        }
        found.then_some(()).ok_or(MissingNode("RandomNoise"))
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        comfy::workflow::api::{ExifExport, MissingNode, PromptNodes},
        types::unit::Px,
        utils::testhelper,
    };

    const SAMPLE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/inputs/jsons/infras/comfyui/workflow-api.json"
    );

    fn nodes() -> Result<PromptNodes, testhelper::Error> {
        let export: ExifExport = testhelper::read_json(SAMPLE)?;
        Ok(export.into_prompt())
    }

    #[test]
    fn shape_test() -> Result<(), testhelper::Error> {
        let data: ExifExport = testhelper::read_json(SAMPLE)?;
        assert_eq!(data.prompt().len(), 10);
        Ok(())
    }

    #[test]
    fn nodes_are_the_bare_map_of_the_export() -> Result<(), Box<dyn std::error::Error>> {
        let export: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(SAMPLE)?)?;
        let from_map: PromptNodes = serde_json::from_value(export["prompt"].clone())?;
        assert_eq!(from_map.len(), 10);
        // and writes back as that same map, which is what ComfyUI takes
        assert_eq!(serde_json::to_value(&from_map)?, export["prompt"]);
        Ok(())
    }

    #[test]
    fn fills_in_the_values() -> Result<(), Box<dyn std::error::Error>> {
        let mut nodes = nodes().map_err(|e| format!("{e:?}"))?;
        nodes.set_positive("a new scene").unwrap();
        nodes.set_latent(Px(480), Px(640), 2).unwrap();
        nodes.set_sampling(42, 7).unwrap();
        let value = serde_json::to_value(&nodes)?;
        let inputs = |class: &str| {
            value
                .as_object()
                .unwrap()
                .values()
                .find(|node| node["class_type"] == class)
                .map(|node| node["inputs"].clone())
                .unwrap_or_else(|| panic!("no {class} node"))
        };
        assert_eq!(inputs("KSampler")["seed"], 42);
        assert_eq!(inputs("KSampler")["steps"], 7);
        assert_eq!(inputs("EmptySD3LatentImage")["width"], 480);
        assert_eq!(inputs("EmptySD3LatentImage")["batch_size"], 2);
        Ok(())
    }

    const LTX: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/inputs/jsons/infras/comfyui/workflows/i2v-ltx.json"
    );

    /// the nodes of the LTX sample: the file wraps them in `{ "meta", "nodes" }`
    fn ltx_nodes() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(LTX)?)?;
        Ok(file["nodes"].clone())
    }

    #[test]
    fn the_ltx_template_survives_being_read_and_written() -> Result<(), Box<dyn std::error::Error>>
    {
        let original = ltx_nodes()?;
        let nodes: PromptNodes = serde_json::from_value(original.clone())?;
        assert_eq!(nodes.len(), 54);
        assert_eq!(serde_json::to_value(&nodes)?, original);
        Ok(())
    }

    #[test]
    fn fills_in_an_ltx_template() -> Result<(), Box<dyn std::error::Error>> {
        let mut nodes: PromptNodes = serde_json::from_value(ltx_nodes()?)?;
        nodes.set_input_image("photo.png", None).unwrap();
        nodes.set_video_prompt("a dog runs").unwrap();
        nodes.set_duration(6).unwrap();
        nodes.set_frame_rate(24).unwrap();
        nodes.set_noise_seed(7).unwrap();
        let v = serde_json::to_value(&nodes)?;
        assert_eq!(v["269"]["inputs"]["image"], "photo.png");
        assert_eq!(v["320:319"]["inputs"]["value"], "a dog runs");
        assert_eq!(v["320:301"]["inputs"]["value"], 6);
        assert_eq!(v["320:300"]["inputs"]["value"], 24);
        assert_eq!(v["320:276"]["inputs"]["noise_seed"], 7);
        assert_eq!(v["320:277"]["inputs"]["noise_seed"], 7);
        // what isn't ours stays: the other ints (linked to the image size), the model names
        assert_eq!(
            v["320:299"]["inputs"]["value"],
            serde_json::json!(["333", 1])
        );
        assert_eq!(
            v["320:317"]["inputs"]["text_encoder"],
            "gemma-3-12b-it-heretic-v2.safetensors"
        );
        Ok(())
    }

    const MINIMAX: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/inputs/jsons/infras/comfyui/workflows/i2v-minimax.json"
    );

    /// MiniMax takes its inputs from the same titled nodes as LTX: only its model loader differs.
    #[test]
    fn a_minimax_template_takes_the_same_inputs() -> Result<(), Box<dyn std::error::Error>> {
        let mut file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(MINIMAX)?)?;
        let mut nodes: PromptNodes = serde_json::from_value(file["nodes"].take())?;
        nodes.set_input_image("photo.png", None).unwrap();
        nodes.set_video_prompt("a dog runs").unwrap();
        nodes.set_duration(6).unwrap();
        nodes.set_frame_rate(30).unwrap();
        nodes.set_noise_seed(7).unwrap();
        nodes.set_video_file_stem("alice-1-abc").unwrap();
        let v = serde_json::to_value(&nodes)?;
        assert_eq!(v["114"]["inputs"]["image"], "photo.png");
        assert_eq!(v["130"]["inputs"]["value"], "a dog runs");
        assert_eq!(v["133"]["inputs"]["value"], 6);
        assert_eq!(v["131"]["inputs"]["value"], 30);
        assert_eq!(v["105:15"]["inputs"]["noise_seed"], 7);
        assert_eq!(v["92"]["inputs"]["filename_prefix"], "video/alice-1-abc");
        // the MiniMax node, the length and Create Video read them
        assert_eq!(
            v["105:104"]["inputs"]["prompt"],
            serde_json::json!(["130", 0])
        );
        assert_eq!(
            v["105:107"]["inputs"]["values.a"],
            serde_json::json!(["133", 0])
        );
        assert_eq!(
            v["105:107"]["inputs"]["values.b"],
            serde_json::json!(["131", 0])
        );
        assert_eq!(
            v["132"]["inputs"]["values.a"],
            serde_json::json!(["131", 0])
        );
        assert_eq!(v["105:91"]["inputs"]["fps"], serde_json::json!(["132", 0]));
        Ok(())
    }

    #[test]
    fn the_video_is_saved_under_the_given_name_in_the_same_folder(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut nodes: PromptNodes = serde_json::from_value(ltx_nodes()?)?;
        let before = serde_json::to_value(&nodes)?;
        assert_eq!(
            before["75"]["inputs"]["filename_prefix"],
            "video/LTX_2.3_i2v"
        );
        nodes.set_video_file_stem("alice-1-abc").unwrap();
        let after = serde_json::to_value(&nodes)?;
        assert_eq!(
            after["75"]["inputs"]["filename_prefix"],
            "video/alice-1-abc"
        );
        // nothing else of the node changed
        assert_eq!(
            after["75"]["inputs"]["format"],
            before["75"]["inputs"]["format"]
        );
        Ok(())
    }

    #[test]
    fn megapixels_go_into_the_scale_node_and_a_template_without_one_is_left_alone() {
        let mut nodes: PromptNodes = serde_json::from_value(serde_json::json!({
            "119": {"class_type": "ImageScaleToTotalPixels", "inputs": {"megapixels": 0.4, "resolution_steps": 32}, "_meta": {"title": "Megapixels"}}
        }))
        .unwrap();
        nodes.set_megapixels(0.6);
        let v = serde_json::to_value(&nodes).unwrap();
        assert_eq!(v["119"]["inputs"]["megapixels"], 0.6);
        assert_eq!(v["119"]["inputs"]["resolution_steps"], 32);

        let mut ltx: PromptNodes = serde_json::from_value(ltx_nodes().unwrap()).unwrap();
        let before = serde_json::to_value(&ltx).unwrap();
        ltx.set_megapixels(0.6);
        assert_eq!(serde_json::to_value(&ltx).unwrap(), before);
    }

    #[test]
    fn a_prefix_without_a_folder_is_replaced_whole() {
        let mut nodes: PromptNodes = serde_json::from_value(serde_json::json!({
            "1": {"class_type": "SaveVideo", "inputs": {"filename_prefix": "clip", "video": ["2", 0]}, "_meta": {"title": "Save"}}
        }))
        .unwrap();
        nodes.set_video_file_stem("x").unwrap();
        assert_eq!(
            serde_json::to_value(&nodes).unwrap()["1"]["inputs"]["filename_prefix"],
            "x"
        );
    }

    #[test]
    fn a_t2i_template_is_not_an_ltx_one() -> Result<(), testhelper::Error> {
        let mut nodes = nodes()?;
        assert_eq!(
            nodes.set_input_image("x", None),
            Err(MissingNode("LoadImage"))
        );
        assert_eq!(nodes.set_noise_seed(1), Err(MissingNode("RandomNoise")));
        assert_eq!(
            nodes.set_video_file_stem("x"),
            Err(MissingNode("SaveVideo"))
        );
        Ok(())
    }

    #[test]
    fn an_empty_graph_misses_every_node() {
        let mut nodes: PromptNodes = serde_json::from_str("{}").unwrap();
        assert!(nodes.is_empty());
        assert_eq!(nodes.set_sampling(1, 1), Err(MissingNode("KSampler")));
        assert_eq!(nodes.set_positive("x"), Err(MissingNode("KSampler")));
        assert_eq!(
            nodes.set_latent(Px(1), Px(1), 1),
            Err(MissingNode("EmptySD3LatentImage"))
        );
    }
}

// use serde::{de::Error as _, Deserialize, Deserializer, Serialize};

pub struct InferenceConfig<T> {
    pub todo: T,
}
// use crate::storage::StoragePath;
// use pkg::{
//     prompt::{evaluated::Compiled, raw::Raw},
//     types::{strings::URL, unit},
// };

// #[derive(Debug, Clone, Serialize, Deserialize)]
// pub struct WorkflowId(pub String);
// pub trait Inferrable {}
// // impl Inferrable for Raw {}

// // #[derive(Debug, Serialize, Deserialize, Clone)]
// // pub struct InferenceConfig {
// //     pub workflow_id: Option<StoragePath>,
// //     pub loras: Vec<StoragePath>,
// //     pub checkpoint: String,
// //     // pub image: Prompt<S>,
// //     pub negative: String,
// //     pub width: unit::Px,
// //     pub height: unit::Px,
// //     pub steps: unit::Index1,
// //     /// how many image generated per request
// //     #[serde(deserialize_with = "deserialize_n_iter")]
// //     pub n_iter: unit::Index1,
// //     pub seed: i32,
// //     /// workflow will iterate for each node
// //     /// if a node that consume reference, the next node
// //     /// that need reference will use the next reference
// //     /// eg: if node 3 use reference it use references[0]
// //     /// then if node 5 also need reference, it'll use references[1]
// //     pub references: Vec<URL>,
// // }

// // fn deserialize_n_iter<'de, D>(deserializer: D) -> Result<unit::Index1, D::Error>
// // where
// //     D: Deserializer<'de>,
// // {
// //     let n_iter = unit::Index1::deserialize(deserializer)?;
// //     // for now limited to 5 because each image can take upto 12 seconds to generate.
// //     // and the agent sending request to comfyui is waiting the whole batch to complete.
// //     // which will timed out and not considered task completed.
// //     if n_iter.0 >= 5 {
// //         return Err(D::Error::custom("n_iter must be less than 5"));
// //     }
// //     Ok(n_iter)
// // }

// // // #[derive(Debug, Serialize, Deserialize, Clone)]
// // // pub struct InferenceArgs {
// // //     pub config: InferenceConfig<Compiled>,
// // // }

// // // impl InferenceConfig<String> {
// // //     pub fn infer(&self) -> InferenceConfig<RawTemplate>
// // // }

// // #[cfg(test)]
// // mod tests {
// //     use crate::commands::inference::InferenceConfig;

// //     #[test]
// //     fn shape_test() {
// //         let buffer = std::fs::read(concat!(
// //             env!("CARGO_MANIFEST_DIR"),
// //             "/../../samples/inputs/jsons/domain/commands/inference.json"
// //         ))
// //         .expect("cannot find inference.json");
// //         let cfg: InferenceConfig<String> = serde_json::from_slice(&buffer)
// //             .expect("cannot deserialize buffer to InferenceConfig<String>");
// //         assert_eq!(cfg.height.0, 968);
// //         assert_eq!(cfg.width.0, 720);
// //         assert!(cfg.positive.starts_with("(( highly detailed, photograph"));
// //         assert!(cfg.positive.ends_with("\nADDCOMM"));
// //         assert_eq!(cfg.loras.len(), 2);
// //         let workflow_id = cfg.workflow_id.expect("workflow is null");
// //         assert_eq!(workflow_id.0, "test-wf-1");
// //     }
// // }

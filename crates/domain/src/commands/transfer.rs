//! A queued model download, as it is handed to a worker that has no AWS keys (a dash box): it gets
//! the work from the api instead of reading the queue.

use pkg::{civitai::typing::ModelCategory, id::InferenceModelId, types::strings::URL};
use serde::{Deserialize, Serialize};

use crate::commands::command::{ActionId, CommandDomain};

/// What civitai says about one version, and where its file can be fetched from without the key.
///
/// No `Debug`: the url is signed, and whoever has it can download the file for as long as it lives
/// (24 hours when looked at).
#[derive(Clone)]
pub struct ResolvedModel {
    pub version: InferenceModelId,
    /// `<model>-<version>`, as `ModelVersionDTO::name` makes it. Civitai's text: not safe as a
    /// file name until `box_filename` has been over it
    pub name: String,
    pub folder: ModelCategory,
    pub url: URL,
    /// hex, of the whole file. `None` if civitai gives none: the download is then not checked
    pub sha256: Option<String>,
    /// bytes
    pub size: Option<u64>,
}

/// One download, for the worker to do. It is the whole of what the worker is told.
///
/// The file goes to `<ComfyUI>/models/<folder>/<filename>`.
///
/// No `Debug`: see `ResolvedModel`.
#[derive(Clone, Serialize, Deserialize)]
pub struct TransferJob {
    /// the queued command this is: what `finish` answers
    pub action_id: ActionId,
    pub folder: ModelCategory,
    /// a bare file name, never a path
    pub filename: String,
    pub url: URL,
    pub sha256: Option<String>,
    pub size: Option<u64>,
}

/// The next download a box should do, out of the commands in progress: the lowest `priority` one
/// whose action is a network command from civitai to the local machine. Everything else
/// (inference, compute, from s3) is left alone.
///
/// `dst.path` and `dst.forward` are **ignored**: the box decides where files go, and it can't store
/// to model storage (no multipart upload for a worker yet). So a command queued with `forward` is
/// completed by a box without the model reaching storage.
pub fn pick_download(_commands: &[CommandDomain]) -> Option<(&CommandDomain, &InferenceModelId)> {
    todo!("work: the lowest priority in-progress civitai-to-local network command, if any")
}

/// `<version id>_<name>.safetensors`: the name the trusted worker gives the same file
/// (`CivitaiAPI::abs_path`), so a workflow finds it on both machines.
///
/// `name` is civitai's text: no `/`, `\\`, or control character may come through.
pub fn box_filename(_version: &InferenceModelId, _name: &str) -> String {
    todo!("work: <version>_<name>.safetensors, with nothing in it that leaves the folder")
}

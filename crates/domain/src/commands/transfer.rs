//! A queued model download, as it is handed to a worker that has no AWS keys (a dash box): it gets
//! the work from the api instead of reading the queue.

use pkg::{civitai::typing::ModelCategory, id::InferenceModelId, types::strings::URL};
use serde::{Deserialize, Serialize};

use crate::commands::command::ActionId;

/// What civitai says about one version, and where its file can be fetched from without the key.
///
/// No `Debug`: the url is signed, and whoever has it can download the file for as long as it lives
/// (24 hours when looked at).
#[derive(Clone)]
pub struct ResolvedModel {
    pub version: InferenceModelId,
    /// the file's own name on civitai, extension included. Civitai's text: not safe as a file
    /// name until `box_filename` has been over it
    pub filename: String,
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

/// Civitai's own file name, made safe: no `/`, `\\`, or control character, and not `.` or `..`.
///
/// Two versions that name their file the same share it on the box: the later one replaces it.
pub fn box_filename(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    match name.as_str() {
        "" | "." | ".." => "_".into(),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_leave_the_folder() {
        assert_eq!(
            box_filename("../a/b\\c\n.safetensors"),
            ".._a_b_c_.safetensors"
        );
        assert_eq!(box_filename(".."), "_");
        assert_eq!(box_filename("Nova_V10.safetensors"), "Nova_V10.safetensors");
    }
}

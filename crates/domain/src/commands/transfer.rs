//! A queued model download, as it is handed to a worker that has no AWS keys (a dash box): it gets
//! the work from the api instead of reading the queue.

use pkg::{civitai::typing::ModelCategory, id::InferenceModelId, types::strings::URL};
use serde::{Deserialize, Serialize};

use crate::commands::{
    command::{Action, ActionId, CommandDomain, CommandStage},
    network::{ModelDst, ModelSrc},
};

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

/// The next download a box should do, out of the commands in progress: the lowest `priority` one
/// whose action is a network command from civitai to the local machine. Everything else
/// (inference, compute, from s3) is left alone.
///
/// `dst.path` and `dst.forward` are **ignored**: the box decides where files go, and it can't store
/// to model storage (no multipart upload for a worker yet). So a command queued with `forward` is
/// completed by a box without the model reaching storage.
pub fn pick_download(commands: &[CommandDomain]) -> Option<(&CommandDomain, &InferenceModelId)> {
    commands
        .iter()
        .filter(|command| command.stage == CommandStage::InProgress)
        .filter_map(|command| match &command.action {
            Action::Network(args) => match (&args.src, &args.dst) {
                (ModelSrc::Civitai(version), ModelDst::Local(_)) => Some((command, version)),
                _ => None,
            },
            _ => None,
        })
        .min_by_key(|(command, _)| command.priority)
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
    use crate::commands::network::{LocalArgs, NetworkArgs, S3Args};

    fn command(id: &str, priority: u64, src: ModelSrc, dst: ModelDst) -> CommandDomain {
        CommandDomain::network(ActionId(id.into()), NetworkArgs::new(src, dst), priority)
    }

    fn local() -> ModelDst {
        ModelDst::Local(
            serde_json::from_value::<LocalArgs>(serde_json::json!({
                "forward": false, "path": "models/"
            }))
            .unwrap(),
        )
    }

    fn s3() -> S3Args {
        serde_json::from_value(serde_json::json!({"bucket": "b", "path": "p"})).unwrap()
    }

    fn civitai(id: &str, priority: u64) -> CommandDomain {
        command(
            id,
            priority,
            ModelSrc::Civitai(InferenceModelId(priority as u32)),
            local(),
        )
    }

    #[test]
    fn the_lowest_priority_civitai_download_is_picked() {
        let commands = [civitai("late", 9), civitai("soon", 2)];
        let (command, version) = pick_download(&commands).unwrap();
        assert_eq!(command.action_id.0, "soon");
        assert_eq!(version.0, 2);
    }

    #[test]
    fn everything_else_is_left_alone() {
        let mut done = civitai("done", 1);
        done.stage = CommandStage::Completed;
        let commands = [
            done,
            command("from-s3", 1, ModelSrc::S3(s3()), local()),
            command(
                "to-s3",
                1,
                ModelSrc::Civitai(InferenceModelId(1)),
                ModelDst::S3(s3()),
            ),
        ];
        assert!(pick_download(&commands).is_none());
    }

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

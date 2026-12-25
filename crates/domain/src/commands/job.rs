//! The work a box takes from the api: it has no AWS keys, so it can't read the queue itself.

use serde::{Deserialize, Serialize};

use crate::{
    commands::{
        command::{Action, ActionId, CommandDomain, CommandStage},
        network::{ModelDst, ModelSrc},
        transfer::TransferJob,
    },
    storyboard::prepared::Prepared,
};

/// One thing to do. No `Debug`: a transfer holds a signed url.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Job {
    Transfer(TransferJob),
    Inference(Box<InferenceJob>),
}

/// One task of a queued batch, not the whole command.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InferenceJob {
    pub action_id: ActionId,
    /// the task's index in the batch: `finish` sends it back
    pub step: usize,
    /// the ComfyUI prompt id, the same each time this task is handed out, so that asking again
    /// waits for the earlier submission instead of generating twice
    pub prompt_id: String,
    pub task: Prepared,
}

/// The command a box should work on next, out of the ones in progress: the lowest `priority` one
/// that is inference, or a network command from civitai to the local machine. Everything else
/// (compute, from s3) is left alone.
///
/// For a download `dst.path` and `dst.forward` are **ignored**: the box decides where files go,
/// and it can't store to model storage (no multipart upload for a worker yet).
pub fn pick_job(commands: &[CommandDomain]) -> Option<&CommandDomain> {
    commands
        .iter()
        .filter(|command| command.stage == CommandStage::InProgress)
        .filter(|command| match &command.action {
            Action::InferenceT2I(_) => true,
            Action::Network(args) => matches!(
                (&args.src, &args.dst),
                (ModelSrc::Civitai(_), ModelDst::Local(_))
            ),
            Action::Compute(_) => false,
        })
        .min_by_key(|command| command.priority)
}

#[cfg(test)]
mod tests {
    use pkg::id::InferenceModelId;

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
        let src = ModelSrc::Civitai(InferenceModelId(1));
        command(id, priority, src, local())
    }

    #[test]
    fn the_lowest_priority_job_is_picked() {
        let commands = [civitai("late", 9), civitai("soon", 2)];
        assert_eq!(pick_job(&commands).unwrap().action_id.0, "soon");
    }

    #[test]
    fn everything_else_is_left_alone() {
        let mut done = civitai("done", 1);
        done.stage = CommandStage::Completed;
        let to_s3 = ModelDst::S3(s3());
        let commands = [
            done,
            command("from-s3", 1, ModelSrc::S3(s3()), local()),
            command("to-s3", 1, ModelSrc::Civitai(InferenceModelId(1)), to_s3),
        ];
        assert!(pick_job(&commands).is_none());
    }
}

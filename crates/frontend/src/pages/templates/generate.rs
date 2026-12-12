//! Queueing a scene for the agent to generate.

use domain::{
    commands::command::ActionId,
    storyboard::{prepared::Prepared, storyline::StorylineId},
};
use leptos::prelude::*;
use pkg::comfy::workflow::template::ModelSlot;

use super::Doc;
use crate::api::plap::PlapApi;

/// How the last request to generate a scene went.
#[derive(Clone)]
pub(super) enum Generation {
    Sending,
    /// the id of the queued command
    Queued(ActionId),
    /// the ids of the prompts that were sent to the server, without a queue
    Sent(Vec<String>),
    Failed(String),
}

impl Doc {
    /// Marks scene `key` as being sent and returns the task to queue. `None` if
    /// it's already being sent, or isn't ready, which is then recorded.
    fn start_generate(&mut self, key: usize) -> Option<(StorylineId, Prepared)> {
        if matches!(self.generations.get(&key), Some(Generation::Sending)) {
            return None;
        }
        match self.prepare(key) {
            Ok(task) => {
                self.generations.insert(key, Generation::Sending);
                Some((self.storyline.id.clone(), task))
            }
            Err(reason) => {
                let failed = Generation::Failed(reason.to_string());
                self.generations.insert(key, failed);
                None
            }
        }
    }

    /// Scene `key` as the agent needs it, or why it can't be built yet.
    fn prepare(&self, key: usize) -> Result<Prepared, &'static str> {
        if self.refining.contains(&key) {
            return Err("Wait for the refinement to finish");
        }
        if self.is_uploading(key) {
            return Err("Wait for the image to finish uploading");
        }
        let workflow = self
            .storyline
            .workflow
            .clone()
            .ok_or("Choose a workflow first")?;
        let slots = self
            .slots
            .as_ref()
            .ok_or("Wait for the workflow's models to load")?;
        let unpicked = |slot: &ModelSlot| {
            !self
                .storyline
                .models
                .get(&slot.slot)
                .is_some_and(|file| !file.is_empty())
        };
        if slots.iter().any(unpicked) {
            return Err("Pick a model for every slot of the workflow");
        }
        let draft = self.scene(key).ok_or("The scene was deleted")?;
        let evaluated = draft
            .evaluated
            .clone()
            .filter(|e| !e.finalized().0.trim().is_empty())
            .ok_or("The prompt is empty")?;
        Ok(Prepared {
            workflow: Some(workflow),
            models: self.storyline.models.clone(),
            evaluated,
            args: draft.args.clone(),
        })
    }
}

/// Queues scene `key` as it is now. Safe to outlive the page.
pub(super) async fn generate_scene(doc: RwSignal<Doc>, api: PlapApi, key: usize) {
    let Some((storyline, task)) = doc.try_update(|d| d.start_generate(key)).flatten() else {
        return;
    };
    let outcome = match api.generate(&storyline, task).await {
        Ok(response) => match response.command {
            Some(command) => Generation::Queued(command.action_id),
            None => Generation::Sent(response.prompt_ids),
        },
        Err(e) => Generation::Failed(format!("Failed to queue: {e}")),
    };
    doc.try_update(|d| {
        if d.scene(key).is_some() {
            d.generations.insert(key, outcome);
        }
    });
}

/// The generate button of scene `scene`, with how the last request went.
#[component]
pub(super) fn GenerateButton(
    doc: RwSignal<Doc>,
    scene: usize,
    on_generate: Callback<()>,
) -> impl IntoView {
    let generation = move || doc.with(|d| d.generations.get(&scene).cloned());
    let sending = move || matches!(generation(), Some(Generation::Sending));
    let refining = move || doc.with(|d| d.refining.contains(&scene));

    view! {
        <button
            class="ghost-btn"
            title="Ctrl+Enter"
            disabled=move || sending() || refining()
            on:click=move |_| on_generate.run(())
        >
            {move || if sending() { "Queueing…" } else { "Generate" }}
        </button>
        {move || match generation() {
            Some(Generation::Queued(id)) => {
                Some(
                    view! {
                        <p class="muted">"Queued " <span class="cmd-id">{id.to_string()}</span></p>
                    }
                        .into_any(),
                )
            }
            Some(Generation::Failed(e)) => {
                Some(view! { <p class="auth-error">{e}</p> }.into_any())
            }
            Some(Generation::Sent(ids)) => {
                Some(
                    view! {
                        <p class="muted">"Sent to the server " <span class="cmd-id">{ids.join(", ")}</span></p>
                    }
                        .into_any(),
                )
            }
            Some(Generation::Sending) | None => None,
        }}
    }
}

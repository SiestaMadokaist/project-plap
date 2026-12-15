//! Sending a scene to be generated: queued for the worker, or called straight on the server.

use domain::{
    commands::command::ActionId,
    storyboard::{
        inference::InferenceArgs,
        prepared::Prepared,
        storyline::{StorylineId, StorylineType},
    },
};
use leptos::prelude::*;
use pkg::{
    comfy::workflow::template::ModelSlot,
    types::{
        range::RangeSlice,
        unit::{Index1, INDEX_FIRST},
    },
};

use super::Doc;
use crate::{api::plap::PlapApi, components::range_slider::RangeSlider};

/// The APIs a scene can be sent through: a queued t2i scene goes to `t2i`, a
/// queued i2v scene to `i2v`, and any scene that is called to `direct`.
#[derive(Clone)]
pub(super) struct Senders {
    pub t2i: PlapApi,
    pub i2v: PlapApi,
    pub direct: PlapApi,
}

impl Senders {
    fn queue_for(&self, tipe: StorylineType) -> &PlapApi {
        match tipe {
            StorylineType::T2I => &self.t2i,
            StorylineType::I2V => &self.i2v,
        }
    }
}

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
    fn start_generate(&mut self, key: usize) -> Option<(StorylineId, StorylineType, Prepared)> {
        if matches!(self.generations.get(&key), Some(Generation::Sending)) {
            return None;
        }
        match self.prepare(key) {
            Ok(task) => {
                self.generations.insert(key, Generation::Sending);
                Some((self.storyline.id.clone(), self.storyline.tipe, task))
            }
            Err(reason) => {
                let failed = Generation::Failed(reason.to_string());
                self.generations.insert(key, failed);
                None
            }
        }
    }

    /// Marks the scenes in `range` as being sent and returns their tasks, in
    /// order. All or none: the first scene that isn't ready is the error.
    fn start_queue(&mut self, range: RangeSlice) -> Result<Vec<(usize, Prepared)>, String> {
        let keys = range
            .slice(self.keys.clone())
            .map_err(|_| "Those scenes aren't there any more".to_string())?;
        let mut tasks = Vec::with_capacity(keys.len());
        for (number, key) in (range.from().0..).zip(keys) {
            if matches!(self.generations.get(&key), Some(Generation::Sending)) {
                return Err(format!("Scene #{number} is already being sent"));
            }
            // picks up edits still waiting on the debounce, and storyline params
            self.evaluate(key);
            if let Some(error) = self.errors.get(&key) {
                return Err(format!("Scene #{number}: {error}"));
            }
            let task = self
                .prepare(key)
                .map_err(|reason| format!("Scene #{number}: {reason}"))?;
            tasks.push((key, task));
        }
        for (key, _) in &tasks {
            self.generations.insert(*key, Generation::Sending);
        }
        Ok(tasks)
    }

    /// Records how sending scene `key` went, unless it has been deleted.
    fn finish_generate(&mut self, key: usize, outcome: Generation) {
        if self.scene(key).is_some() {
            self.generations.insert(key, outcome);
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
        let meta = self
            .meta
            .as_ref()
            .ok_or("Wait for the workflow's models to load")?;
        let unpicked = |slot: &ModelSlot| {
            !self
                .storyline
                .models
                .get(&slot.slot)
                .is_some_and(|file| !file.is_empty())
        };
        if meta.models.iter().any(unpicked) {
            return Err("Pick a model for every slot of the workflow");
        }
        let draft = self.scene(key).ok_or("The scene was deleted")?;
        let evaluated = draft
            .evaluated
            .clone()
            .filter(|e| !e.finalized().0.trim().is_empty())
            .ok_or("The prompt is empty")?;
        if let InferenceArgs::Anima(t2i) = &draft.args {
            if !t2i.loras.is_empty() && meta.loras.is_none() {
                return Err("This workflow takes no LoRA: remove the scene's LoRAs");
            }
        }
        let mut args = draft.args.clone();
        if let InferenceArgs::LTX(i2v) = &mut args {
            // kept in the draft, for switching back to a workflow that takes one
            if meta.last_frame.is_none() {
                i2v.last_image_ref = None;
            }
        }
        Ok(Prepared {
            workflow: Some(workflow),
            // signed by the api
            output_stem: None,
            models: self.storyline.models.clone(),
            evaluated,
            args,
        })
    }
}

/// Where a scene is sent: the worker's queue, or straight to the GPU server.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    Queue,
    Call,
}

/// Sends scene `key` as it is now, by `route`. Safe to outlive the page.
pub(super) async fn generate_scene(doc: RwSignal<Doc>, senders: Senders, key: usize, route: Route) {
    let Some((storyline, tipe, task)) = doc.try_update(|d| d.start_generate(key)).flatten() else {
        return;
    };
    let outcome = match route {
        Route::Queue => match senders.queue_for(tipe).queue(&storyline, vec![task]).await {
            Ok(response) => Generation::Queued(response.command.action_id),
            Err(e) => Generation::Failed(format!("Failed to queue: {e}")),
        },
        Route::Call => match senders.direct.call(task).await {
            Ok(response) => Generation::Sent(response.prompt_ids),
            Err(e) => Generation::Failed(format!("Failed to send: {e}")),
        },
    };
    doc.try_update(|d| d.finish_generate(key, outcome));
}

/// Queues the scenes in `range` as one command, and says how it went in `note`.
/// Safe to outlive the page.
async fn queue_scenes(
    doc: RwSignal<Doc>,
    senders: Senders,
    range: RangeSlice,
    note: RwSignal<Option<Result<String, String>>>,
) {
    let Some(started) = doc.try_update(|d| {
        let tasks = d.start_queue(range)?;
        Ok::<_, String>((d.storyline.id.clone(), d.storyline.tipe, tasks))
    }) else {
        return;
    };
    let (storyline, tipe, tasks) = match started {
        Ok(started) => started,
        Err(reason) => {
            note.try_set(Some(Err(reason)));
            return;
        }
    };
    note.try_set(None);
    let (keys, tasks): (Vec<usize>, Vec<Prepared>) = tasks.into_iter().unzip();
    let count = keys.len();
    let outcome = match senders.queue_for(tipe).queue(&storyline, tasks).await {
        Ok(response) => Generation::Queued(response.command.action_id),
        Err(e) => Generation::Failed(format!("Failed to queue: {e}")),
    };
    note.try_set(Some(match &outcome {
        Generation::Failed(e) => Err(e.clone()),
        _ => Ok(format!("Queued {count} as one command")),
    }));
    doc.try_update(|d| {
        for key in keys {
            d.finish_generate(key, outcome.clone());
        }
    });
}

/// Picks a run of scenes with one slider, and queues them together.
#[component]
pub(super) fn QueueRange(doc: RwSignal<Doc>, senders: StoredValue<Senders>) -> impl IntoView {
    let count = Memo::new(move |_| doc.with(|d| i32::try_from(d.keys.len()).unwrap_or(i32::MAX)));
    // `None` until the slider is touched: every scene
    let picked = RwSignal::new(None::<RangeSlice>);
    let range = Signal::derive(move || {
        let last = Index1(count.get().max(INDEX_FIRST.0));
        match picked.get() {
            // scenes may have been deleted since it was picked
            Some(r) => RangeSlice::new(r.from().min(last), r.to().min(last)),
            None => RangeSlice::new(INDEX_FIRST, last),
        }
    });
    let note = RwSignal::new(None::<Result<String, String>>);
    let sending = move || {
        doc.with(|d| {
            d.generations
                .values()
                .any(|g| matches!(g, Generation::Sending))
        })
    };

    let label = move || {
        let (from, to) = (range.get().from().0, range.get().to().0);
        if from == to {
            format!("Scene #{from}")
        } else {
            format!("Scenes #{from}–#{to}")
        }
    };
    let on_queue = move |_| {
        leptos::task::spawn_local(queue_scenes(
            doc,
            senders.get_value(),
            range.get_untracked(),
            note,
        ));
    };

    view! {
        // nothing to pick from with a single scene
        <Show when=move || { count.get() > 1 }>
            <div class="queue-range">
                <span class="field-label">{label}</span>
                <RangeSlider
                    max=count.into()
                    value=range
                    on_change=Callback::new(move |r| picked.set(Some(r)))
                />
                <button class="ghost-btn" disabled=sending on:click=on_queue>
                    {move || {
                        let size = range.get().to().0 - range.get().from().0 + 1;
                        format!("Queue {size}")
                    }}
                </button>
            </div>
            {move || {
                note.get()
                    .map(|outcome| match outcome {
                        Ok(text) => view! { <p class="muted">{text}</p> }.into_any(),
                        Err(text) => view! { <p class="auth-error">{text}</p> }.into_any(),
                    })
            }}
        </Show>
    }
}

/// The generate button of scene `scene`, with how the last request went.
#[component]
pub(super) fn GenerateButton(
    doc: RwSignal<Doc>,
    scene: usize,
    on_generate: Callback<Route>,
) -> impl IntoView {
    let generation = move || doc.with(|d| d.generations.get(&scene).cloned());
    let sending = move || matches!(generation(), Some(Generation::Sending));
    let refining = move || doc.with(|d| d.refining.contains(&scene));

    view! {
        <div class="generate-row">
        <button
            class="ghost-btn"
            title="Ctrl+Enter"
            disabled=move || sending() || refining()
            on:click=move |_| on_generate.run(Route::Queue)
        >
            {move || if sending() { "Sending…" } else { "Queue" }}
        </button>
        <button
            class="ghost-btn"
            title="Ctrl+` · straight to the server, no queue"
            disabled=move || sending() || refining()
            on:click=move |_| on_generate.run(Route::Call)
        >
            "Call"
        </button>
        </div>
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

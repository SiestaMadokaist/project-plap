//! Queueing scenes for the worker to generate.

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
use crate::{api::plap::PlapApi, components::range_slider::RangeSlider, i2v_host::I2vHost};

/// How scenes reach the GPU: queued for the worker, or sent straight to it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Delivery {
    Queue,
    Call,
}

/// The APIs a scene is sent through: a t2i scene is queued on `t2i`. An i2v scene
/// goes to `i2v`, queued if that is the remote host and called if it is the local
/// one.
#[derive(Clone)]
pub(super) struct Senders {
    pub t2i: PlapApi,
    pub i2v: PlapApi,
    pub i2v_host: I2vHost,
}

impl Senders {
    fn route(&self, tipe: StorylineType) -> (&PlapApi, Delivery) {
        match (tipe, self.i2v_host) {
            (StorylineType::T2I, _) => (&self.t2i, Delivery::Queue),
            (StorylineType::I2V, I2vHost::Remote) => (&self.i2v, Delivery::Queue),
            (StorylineType::I2V, I2vHost::Local) => (&self.i2v, Delivery::Call),
        }
    }
}

/// What the server made of tasks that were sent.
enum Delivered {
    Queued(ActionId),
    /// one prompt id per task
    Sent(Vec<String>),
}

impl Delivered {
    /// How it went for the `at`-th of the tasks.
    fn generation(&self, at: usize) -> Generation {
        match self {
            Delivered::Queued(id) => Generation::Queued(id.clone()),
            Delivered::Sent(ids) => Generation::Sent(ids.get(at).cloned().into_iter().collect()),
        }
    }
}

/// Sends `tasks` of `storyline`, a scene kind `tipe`, the way `senders` says.
async fn deliver(
    senders: &Senders,
    storyline: &StorylineId,
    tipe: StorylineType,
    tasks: Vec<Prepared>,
) -> Result<Delivered, String> {
    match senders.route(tipe) {
        (api, Delivery::Queue) => api
            .queue(storyline, tasks)
            .await
            .map(|r| Delivered::Queued(r.command.action_id))
            .map_err(|e| format!("Failed to queue: {e}")),
        (api, Delivery::Call) => api
            .call(tasks)
            .await
            .map(|r| Delivered::Sent(r.prompt_ids))
            .map_err(|e| format!("Failed to send: {e}")),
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
        if self.refining.contains_key(&key) {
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
        // appended to the prompt as it is: the refiner never sees it
        let keyword = draft
            .raw
            .compiled_keyword(self.storyline.params.clone())
            .map_err(|_| "Fill in the params the keyword uses")?;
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
            keyword,
            args,
            draft_id: draft.id.clone(),
        })
    }
}

/// Sends scene `key` as it is now. Safe to outlive the page.
pub(super) async fn generate_scene(doc: RwSignal<Doc>, senders: Senders, key: usize) {
    let Some((storyline, tipe, task)) = doc.try_update(|d| d.start_generate(key)).flatten() else {
        return;
    };
    let outcome = match deliver(&senders, &storyline, tipe, vec![task]).await {
        Ok(delivered) => delivered.generation(0),
        Err(e) => Generation::Failed(e),
    };
    doc.try_update(|d| d.finish_generate(key, outcome));
}

/// Sends the scenes in `range` together, as one command or as one call, and says how
/// it went in `note`. Safe to outlive the page.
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
    let delivered = deliver(&senders, &storyline, tipe, tasks).await;
    note.try_set(Some(match &delivered {
        Ok(Delivered::Queued(_)) => Ok(format!("Queued {count} as one command")),
        Ok(Delivered::Sent(_)) => Ok(format!("Sent {count} to the server")),
        Err(e) => Err(e.clone()),
    }));
    doc.try_update(|d| {
        for (at, key) in keys.into_iter().enumerate() {
            let outcome = match &delivered {
                Ok(delivered) => delivered.generation(at),
                Err(e) => Generation::Failed(e.clone()),
            };
            d.finish_generate(key, outcome);
        }
    });
}

/// The run of scenes that Queue, Apply preset and Clear LoRAs act on, so the three can't hit
/// different scenes. The signal is the range kept inside the scenes there are now (they may have
/// been deleted since it was picked), every scene until the slider is touched; the callback sets
/// it.
pub(super) fn shared_range(doc: RwSignal<Doc>) -> (Signal<RangeSlice>, Callback<RangeSlice>) {
    let count = Memo::new(move |_| doc.with(|d| i32::try_from(d.keys.len()).unwrap_or(i32::MAX)));
    // `None` until the slider is touched: every scene
    let picked = RwSignal::new(None::<RangeSlice>);
    let range = Signal::derive(move || {
        let last = Index1(count.get().max(INDEX_FIRST.0));
        match picked.get() {
            Some(r) => RangeSlice::new(r.from().min(last), r.to().min(last)),
            None => RangeSlice::new(INDEX_FIRST, last),
        }
    });
    (range, Callback::new(move |r| picked.set(Some(r))))
}

fn scenes(count: i32) -> &'static str {
    if count == 1 {
        "scene"
    } else {
        "scenes"
    }
}

/// Picks a run of scenes with one slider (`range`, shared with the preset buttons), and sends
/// them together.
#[component]
pub(super) fn QueueRange(
    doc: RwSignal<Doc>,
    senders: StoredValue<Senders>,
    range: Signal<RangeSlice>,
    on_pick: Callback<RangeSlice>,
) -> impl IntoView {
    let count = Memo::new(move |_| doc.with(|d| i32::try_from(d.keys.len()).unwrap_or(i32::MAX)));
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
                    on_change=on_pick
                />
                <button class="primary-btn" disabled=sending on:click=on_queue>
                    {move || {
                        let size = range.get().to().0 - range.get().from().0 + 1;
                        let tipe = doc.with(|d| d.storyline.tipe);
                        match senders.with_value(|s| s.route(tipe).1) {
                            Delivery::Queue => format!("Queue {size} {}", scenes(size)),
                            Delivery::Call => format!("Send {size} {}", scenes(size)),
                        }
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
    on_generate: Callback<()>,
) -> impl IntoView {
    let generation = move || doc.with(|d| d.generations.get(&scene).cloned());
    let sending = move || matches!(generation(), Some(Generation::Sending));
    let refining = move || doc.with(|d| d.refining.contains_key(&scene));

    view! {
        <button
            class="primary-btn"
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
            Some(Generation::Sent(ids)) => {
                Some(
                    view! {
                        <p class="muted">"Sent to the server " <span class="cmd-id">{ids.join(", ")}</span></p>
                    }
                        .into_any(),
                )
            }
            Some(Generation::Failed(e)) => {
                Some(view! { <p class="auth-error">{e}</p> }.into_any())
            }
            Some(Generation::Sending) | None => None,
        }}
    }
}

//! The models a storyline's workflow needs, one per slot, picked from the ones the
//! user may run.

use domain::user::AllowedModel;
use leptos::prelude::*;
use pkg::comfy::workflow::template::{Loader, ModelSlot, WorkflowMeta};
use wasm_bindgen_futures::spawn_local;

use super::Doc;
use crate::api::plap::PlapApi;

/// The models the logged-in user may run: `None` while they load.
pub(super) type UserModels = RwSignal<Option<Result<Vec<AllowedModel>, String>>>;

/// Asks for the list again, for the buttons beside the pickers.
#[derive(Clone, Copy)]
struct Refresh {
    run: Callback<()>,
    running: RwSignal<bool>,
}

/// Fetches the user's models, once for the whole page and again on a refresh.
pub(super) fn load_user_models(plap: StoredValue<PlapApi>) -> UserModels {
    let models: UserModels = RwSignal::new(None);
    let running = RwSignal::new(false);
    // what is listed stays on screen until the answer is in
    let run = Callback::new(move |()| {
        running.set(true);
        spawn_local(async move {
            let listed = plap.get_value().user_models().await;
            models.try_set(Some(
                listed.map_err(|e| format!("Failed to load your models: {e}")),
            ));
            running.try_set(false);
        });
    });
    provide_context(Refresh { run, running });
    run.run(());
    models
}

/// Reads the models again, for one saved since the page was opened.
#[component]
pub(super) fn RefreshModels() -> impl IntoView {
    use_context::<Refresh>().map(|refresh| {
        view! {
            <button
                type="button"
                class="peek-btn"
                disabled=move || refresh.running.get()
                on:click=move |_| refresh.run.run(())
            >
                {move || if refresh.running.get() { "Refreshing…" } else { "Refresh" }}
            </button>
        }
    })
}

/// Where a model is listed from, as shown after its name.
fn source_label(model: &AllowedModel) -> &'static str {
    if model.saved {
        "saved"
    } else {
        "legacy"
    }
}

/// The user's models that `slot` takes, the saved ones first.
fn fitting<'a>(models: &'a [AllowedModel], slot: &ModelSlot) -> Vec<&'a AllowedModel> {
    let mut fit: Vec<_> = models
        .iter()
        .filter(|m| m.loader == slot.loader && m.family == slot.family)
        .collect();
    fit.sort_by_key(|m| !m.saved);
    fit
}

fn loader_label(loader: Loader) -> &'static str {
    match loader {
        Loader::Checkpoint => "checkpoint",
        Loader::Unet => "diffusion model",
        Loader::Lora => "LoRA",
    }
}

/// Keeps only the picks of slots `slots` has, and picks for each empty slot the
/// one model that fits, if only one does.
fn settle(doc: &mut Doc, slots: &[ModelSlot], models: Option<&[AllowedModel]>) {
    let picks = &mut doc.storyline.models;
    picks.retain(|name, _| slots.iter().any(|s| &s.slot == name));
    for slot in slots {
        if picks.contains_key(&slot.slot) {
            continue;
        }
        if let Some([only]) = models.map(|m| fitting(m, slot)).as_deref() {
            picks.insert(slot.slot.clone(), only.file.clone());
        }
    }
}

/// One dropdown per model slot of the picked workflow. `listed` tells whether the
/// picked workflow is one the server lists; the slots of any other aren't asked for.
#[component]
pub(super) fn ModelSlots(
    doc: RwSignal<Doc>,
    plap: StoredValue<PlapApi>,
    user_models: UserModels,
    listed: Signal<bool>,
) -> impl IntoView {
    let kind = doc.with_untracked(|d| d.storyline.tipe.kind());
    let workflow = Memo::new(move |_| doc.with(|d| d.storyline.workflow.clone()));
    let meta = RwSignal::new(None::<Result<WorkflowMeta, String>>);
    // replies to anything but the latest request are dropped
    let latest = StoredValue::new(0_u32);

    // a memo, so that it changes only with the path: `listed` and `wf_path` are
    // worked out again on every edit of the storyline, picking a model included
    let wanted = Memo::new(move |_| workflow.get().filter(|_| listed.get()));
    Effect::new(move |_| {
        let workflow = wanted.get();
        latest.update_value(|id| *id += 1);
        meta.set(None);
        doc.update_untracked(|d| d.meta = None);
        let Some(workflow) = workflow else { return };
        let id = latest.get_value();
        spawn_local(async move {
            let reply = plap.get_value().workflow_meta(kind, workflow.clone()).await;
            if latest.try_get_value() != Some(id) {
                return;
            }
            let reply = reply.map_err(|e| format!("Failed to read {workflow}: {e}"));
            meta.try_set(Some(reply));
        });
    });
    // the picks follow the slots, once both the slots and the user's models are known
    Effect::new(move |_| {
        let Some(Ok(meta)) = meta.get() else { return };
        user_models.with(|models| {
            let models = models
                .as_ref()
                .and_then(|m| m.as_ref().ok())
                .map(Vec::as_slice);
            doc.update(|d| {
                settle(d, &meta.models, models);
                d.meta = Some(meta.clone());
            });
        });
    });

    let account = move || match user_models.get() {
        None => Some("Loading your models…".to_string()),
        Some(Err(e)) => Some(e),
        Some(Ok(m)) if m.is_empty() => Some("No models are enabled for your account.".to_string()),
        Some(Ok(_)) => None,
    };

    let slot_view = move |slot: ModelSlot| {
        let name = slot.slot.clone();
        let picked = {
            let name = name.clone();
            move || doc.with(|d| d.storyline.models.get(&name).cloned())
        };
        let options = user_models
            .get()
            .and_then(Result::ok)
            .map(|models| {
                fitting(&models, &slot)
                    .into_iter()
                    .map(|m| (m.file.clone(), source_label(m)))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let none_fit = options.is_empty().then(|| {
            format!(
                "None of your models fit this slot ({} · {})",
                loader_label(slot.loader),
                slot.family
            )
        });
        // a saved pick the user may no longer run, so it stays visible
        let stale = {
            let picked = picked.clone();
            let options = options.clone();
            move || picked().filter(|file| !options.iter().any(|(f, _)| f == file))
        };
        let on_pick = {
            let name = name.clone();
            move |ev: leptos::ev::Event| {
                let file = event_target_value(&ev);
                doc.update(|d| {
                    if file.is_empty() {
                        d.storyline.models.remove(&name);
                    } else {
                        d.storyline.models.insert(name.clone(), file);
                    }
                });
            }
        };
        let unpicked = picked.clone();
        view! {
            <div class="field-head">
                <label class="field-label">{name.clone()}</label>
                <RefreshModels />
            </div>
            <select class="panel-input" on:change=on_pick>
                <option value="" prop:selected=move || unpicked().is_none()>
                    "— choose a model —"
                </option>
                {move || {
                    stale()
                        .map(|file| {
                            let label = format!("{file} (not allowed for you)");
                            view! { <option value=file prop:selected=true>{label}</option> }
                        })
                }}
                {options
                    .into_iter()
                    .map(|(file, source)| {
                        let picked = picked.clone();
                        let (this, value) = (file.clone(), file.clone());
                        view! {
                            <option
                                value=value
                                prop:selected=move || picked().as_ref() == Some(&this)
                            >
                                {format!("{file} ({source})")}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
            {none_fit.map(|why| view! { <p class="auth-error">{why}</p> })}
        }
    };

    view! {
        {move || account().map(|why| view! { <p class="auth-error">{why}</p> })}
        {move || match meta.get() {
            None => listed.get().then(|| view! { <p class="muted">"Loading the workflow…"</p> }.into_any()),
            Some(Err(e)) => Some(view! { <p class="auth-error">{e}</p> }.into_any()),
            Some(Ok(meta)) => {
                Some(
                    view! {
                        <p class="muted">{meta.label}</p>
                        {meta.models.into_iter().map(slot_view).collect_view()}
                    }
                        .into_any(),
                )
            }
        }}
    }
}

#[cfg(test)]
mod tests {
    use domain::user::AllowedModel;
    use pkg::comfy::workflow::template::{Loader, ModelSlot};

    use super::{source_label, fitting};

    fn model(file: &str, loader: Loader, family: &str) -> AllowedModel {
        AllowedModel {
            file: file.into(),
            loader,
            family: family.into(),
            saved: false,
        }
    }

    #[test]
    fn saved_models_are_listed_first() {
        let mut saved = model("b.safetensors", Loader::Unet, "anima");
        saved.saved = true;
        let models = [model("a.safetensors", Loader::Unet, "anima"), saved];
        let slot = ModelSlot {
            slot: "image".into(),
            titles: vec![],
            loader: Loader::Unet,
            family: "anima".into(),
        };
        let listed: Vec<_> = fitting(&models, &slot)
            .into_iter()
            .map(|m| (m.file.as_str(), source_label(m)))
            .collect();
        assert_eq!(
            listed,
            [("b.safetensors", "saved"), ("a.safetensors", "legacy")]
        );
    }

    #[test]
    fn a_slot_offers_the_models_of_its_loader_and_family() {
        let models = [
            model("ltx.safetensors", Loader::Checkpoint, "ltx"),
            model("ltx-unet.safetensors", Loader::Unet, "ltx"),
            model("anima.safetensors", Loader::Checkpoint, "anima"),
        ];
        let slot = ModelSlot {
            slot: "video".into(),
            titles: vec![],
            loader: Loader::Checkpoint,
            family: "ltx".into(),
        };
        let files: Vec<_> = fitting(&models, &slot)
            .iter()
            .map(|m| m.file.as_str())
            .collect();
        assert_eq!(files, ["ltx.safetensors"]);
    }
}

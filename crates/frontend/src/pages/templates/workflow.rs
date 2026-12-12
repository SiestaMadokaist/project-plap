//! The workflow of a storyline, picked from the ones the server has for its kind, and
//! the models that workflow needs.

use domain::storyboard::workflow::WorkflowName;
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::{
    models::{ModelSlots, UserModels},
    Doc,
};
use crate::api::plap::PlapApi;

#[component]
pub(super) fn WorkflowPicker(
    doc: RwSignal<Doc>,
    plap: StoredValue<PlapApi>,
    user_models: UserModels,
) -> impl IntoView {
    let kind = doc.with_untracked(|d| d.storyline.tipe.kind());
    // `None` while they load
    let workflows = RwSignal::new(None::<Result<Vec<WorkflowName>, String>>);
    let load = move || {
        workflows.set(None);
        spawn_local(async move {
            let listed = plap.get_value().list_workflows(kind).await;
            let listed = listed.map_err(|e| format!("Failed to list workflows: {e}"));
            // a new storyline takes the first one
            if let Some(first) = listed.as_ref().ok().and_then(|l| l.first().cloned()) {
                doc.try_update(|d| {
                    if d.storyline.workflow.is_none() {
                        d.storyline.workflow = Some(first);
                    }
                });
            }
            workflows.try_set(Some(listed));
        });
    };
    load();

    let picked = move || doc.with(|d| d.storyline.workflow.clone());
    // a memo: as a plain closure it would notify on every edit of the storyline
    let listed = Memo::new(move |_| {
        let Some(picked) = picked() else { return false };
        workflows.with(|w| matches!(w, Some(Ok(l)) if l.contains(&picked)))
    });
    let loaded = move || workflows.with(|w| matches!(w, Some(Ok(_))));
    // saved by an older version, or taken off the server
    let unlisted = move || loaded() && picked().is_some() && !listed.get();
    let on_pick = move |ev: leptos::ev::Event| {
        let chosen = WorkflowName::try_from(event_target_value(&ev)).ok();
        doc.update(|d| {
            d.storyline.workflow = chosen;
            // the picks were for the slots of the workflow before
            d.storyline.models.clear();
            d.slots = None;
        });
    };

    view! {
        <label class="field-label">"Workflow"</label>
        <select class="panel-input" on:change=on_pick>
            <option value="" prop:selected=move || picked().is_none()>
                {move || match workflows.get() {
                    None => "Loading…",
                    Some(Ok(l)) if l.is_empty() => "— no workflows on the server —",
                    _ => "— choose a workflow —",
                }}
            </option>
            {move || {
                picked()
                    .filter(|_| loaded() && !listed.get())
                    .map(|stale| {
                        let label = format!("{stale} (not on the server)");
                        view! { <option value=stale.0 prop:selected=true>{label}</option> }
                    })
            }}
            {move || {
                workflows
                    .get()
                    .and_then(Result::ok)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|workflow| {
                        let (label, value) = (workflow.to_string(), workflow.0.clone());
                        let this = workflow.clone();
                        view! {
                            <option
                                value=value
                                prop:selected=move || picked().as_ref() == Some(&this)
                            >
                                {label}
                            </option>
                        }
                    })
                    .collect_view()
            }}
        </select>
        {move || {
            workflows
                .get()
                .and_then(Result::err)
                .map(|e| {
                    view! {
                        <p class="auth-error">{e}</p>
                        <button class="ghost-btn" on:click=move |_| load()>
                            "Retry"
                        </button>
                    }
                })
        }}
        {move || {
            unlisted()
                .then(|| {
                    view! {
                        <p class="auth-error">
                            "This workflow isn't available any more. Pick another one."
                        </p>
                    }
                })
        }}
        <ModelSlots doc plap user_models listed=listed.into() />
    }
}

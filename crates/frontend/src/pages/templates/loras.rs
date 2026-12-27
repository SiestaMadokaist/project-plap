//! The LoRAs of a text-to-image scene, picked from the user's own that fit the
//! storyline's workflow.

use domain::{
    storyboard::inference::{InferenceArgs, MAX_LORAS},
    user::AllowedModel,
};
use leptos::prelude::*;
use pkg::comfy::workflow::template::Loader;

use super::{
    models::{RefreshModels, UserModels},
    Doc,
};
use crate::components::tag_input::TagInput;

/// A LoRA file as shown: without the extension they all have. The value sent
/// keeps it.
fn lora_label(file: &str) -> &str {
    file.strip_suffix(".safetensors").unwrap_or(file)
}

/// The user's LoRAs of `family`.
fn fitting_loras(models: &[AllowedModel], family: &str) -> Vec<String> {
    models
        .iter()
        .filter(|m| m.loader == Loader::Lora && m.family == family)
        .map(|m| m.file.clone())
        .collect()
}

/// The LoRA box of scene `scene`. Hidden when the workflow takes none, unless
/// the scene still has some to remove.
#[component]
pub(super) fn LoraInput(
    doc: RwSignal<Doc>,
    scene: usize,
    user_models: UserModels,
) -> impl IntoView {
    let picked = Memo::new(move |_| {
        doc.with(|d| match d.scene(scene).map(|draft| &draft.args) {
            Some(InferenceArgs::Anima(t2i)) => t2i.loras.clone(),
            _ => Vec::new(),
        })
    });
    // `None` while the workflow isn't known, `Some(None)` if it takes no LoRA
    let family = Memo::new(move |_| {
        doc.with(|d| {
            d.meta
                .as_ref()
                .map(|meta| meta.loras.as_ref().map(|slot| slot.family.clone()))
        })
    });
    let options = Memo::new(move |_| {
        let Some(Some(family)) = family.get() else {
            return Vec::new();
        };
        user_models.with(|models| match models {
            Some(Ok(models)) => fitting_loras(models, &family),
            _ => Vec::new(),
        })
    });

    let on_change = Callback::new(move |loras: Vec<String>| {
        doc.update(|d| {
            if let Some(InferenceArgs::Anima(t2i)) = d.scene_mut(scene).map(|draft| &mut draft.args)
            {
                t2i.loras = loras;
            }
        });
    });

    let shown = move || matches!(family.get(), Some(Some(_))) || !picked.with(Vec::is_empty);
    let problem = move || {
        let family = family.get()?;
        let picked = picked.get();
        let Some(family) = family else {
            return (!picked.is_empty()).then(|| "This workflow takes no LoRA".to_string());
        };
        // the models have their own error, shown with the workflow
        if !user_models.with(|m| matches!(m, Some(Ok(_)))) {
            return None;
        }
        let options = options.get();
        if let Some(file) = picked.iter().find(|f| !options.contains(f)) {
            return Some(format!(
                "{} can't be used with this workflow",
                lora_label(file)
            ));
        }
        options
            .is_empty()
            .then(|| format!("None of your LoRAs fit this workflow ({family})"))
    };

    view! {
        <Show when=shown>
            <div class="lora-input">
                <div class="field-head">
                    <span class="field-label">"LoRAs"</span>
                    <RefreshModels />
                </div>
                <TagInput
                    tags=picked.into()
                    options=options.into()
                    label=lora_label
                    max=MAX_LORAS
                    on_change
                />
                {move || problem().map(|why| view! { <p class="auth-error">{why}</p> })}
            </div>
        </Show>
    }
}

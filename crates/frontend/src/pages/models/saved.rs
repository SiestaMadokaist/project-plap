//! The saved models: added by the vendor's id, then pushed to the queue by name.

use domain::{errors::DomainError, saved_model::SavedModel, saved_model::SavedModelId};
use leptos::prelude::*;
use pkg::{auth::claims::JWT, id::InferenceModelId};
use wasm_bindgen_futures::spawn_local;

use super::{matches_query, Category};
use crate::{api::plap::PlapApi, session};

/// The civitai version id as typed: a positive whole number.
fn parse_version(raw: &str) -> Result<InferenceModelId, String> {
    let trimmed = raw.trim();
    match trimmed.parse() {
        Ok(id) if id > 0 => Ok(InferenceModelId(id)),
        _ => Err(format!("'{trimmed}' is not a valid civitai version id")),
    }
}

/// What an entry is listed as: its file's name, or the model's for one saved without it.
fn title(model: &SavedModel) -> &str {
    model.filename.as_deref().unwrap_or(&model.name)
}

/// In the order of what is shown.
fn sorted(mut models: Vec<SavedModel>) -> Vec<SavedModel> {
    models.sort_by_cached_key(|m| title(m).to_lowercase());
    models
}

/// `models` with `model` in it, in place of the one of the same id, still sorted.
fn with_saved(mut models: Vec<SavedModel>, model: SavedModel) -> Vec<SavedModel> {
    models.retain(|m| m.id.sort_key() != model.id.sort_key());
    models.push(model);
    sorted(models)
}

/// `Model - Version · loras · Anima · 0.2 GiB`: the model's name only when the title is the file's
fn meta_text(model: &SavedModel) -> String {
    let mut parts = vec![
        model
            .filename
            .as_ref()
            .map_or_else(String::new, |_| model.name.clone()),
        model.folder.to_string(),
        model.base_model.clone(),
        model
            .family
            .as_ref()
            .map_or_else(|| "no family".into(), |f| format!("family {f}")),
    ];
    if let Some(size) = model.size {
        parts.push(format!("{:.1} GiB", size as f64 / (1u64 << 30) as f64));
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

#[component]
pub fn SavedModels(
    api: PlapApi,
    /// the list shows the models of this category; saving one switches to its own
    category: RwSignal<Category>,
    query: RwSignal<String>,
    set_session: WriteSignal<Option<JWT>>,
    /// bumped after a push so the queue panel refetches
    bump_queue: WriteSignal<u32>,
) -> impl IntoView {
    let (status, set_status) = signal(String::new());
    let (input, set_input) = signal(String::new());
    let (adding, set_adding) = signal(false);
    // read once, then kept up to date here: `None` while it loads
    let models = RwSignal::new(None::<Result<Vec<SavedModel>, String>>);
    let update = move |change: Box<dyn FnOnce(Vec<SavedModel>) -> Vec<SavedModel>>| {
        models.update(|state| {
            if let Some(Ok(list)) = state {
                *list = change(std::mem::take(list));
            }
        });
    };

    let load = {
        let api = api.clone();
        move || {
            let api = api.clone();
            models.set(None);
            spawn_local(async move {
                let listed = api.list_saved_models().await;
                if matches!(listed, Err(DomainError::NotAllowed(_))) {
                    session::clear();
                    set_session.set(None);
                    return;
                }
                // the page may have been left while it loaded
                models.try_set(Some(listed.map(sorted).map_err(|e| e.to_string())));
            });
        }
    };
    load();

    let add = {
        let api = api.clone();
        move || {
            if adding.get_untracked() {
                return;
            }
            let version = match parse_version(&input.get_untracked()) {
                Ok(version) => version,
                Err(e) => return set_status.set(e),
            };
            set_adding.set(true);
            set_status.set(format!("Looking up civitai {version}…"));
            let api = api.clone();
            spawn_local(async move {
                match api.add_saved_model(SavedModelId::Civitai { version }, None).await {
                    Ok(model) => {
                        set_status.set(format!("Saved {}", model.name));
                        set_input.set(String::new());
                        // where it can be seen
                        category.try_set(Category::of(&model.folder));
                        query.try_set(String::new());
                        update(Box::new(move |list| with_saved(list, model)));
                    }
                    Err(e) => set_status.set(format!("civitai {version} was not saved: {e}")),
                }
                set_adding.set(false);
            });
        }
    };
    let add_on_key = {
        let add = add.clone();
        move |ev: leptos::ev::KeyboardEvent| {
            if ev.key() == "Enter" {
                add();
            }
        }
    };

    let rows = {
        let api = api.clone();
        move |list: Vec<SavedModel>| {
            list.into_iter()
                .map(|model| {
                    let meta = meta_text(&model);
                    let family = model.family.clone().unwrap_or_default();
                    // only a web address is made a link
                    let page = model.page.clone().filter(|p| p.starts_with("https://"));
                    // what it is called in the list, and in what is said about it
                    let name = title(&model).to_string();
                    let id = model.id;
                    let push = {
                        let api = api.clone();
                        let id = id.clone();
                        let name = name.clone();
                        move |_| {
                            let api = api.clone();
                            let name = name.clone();
                            let SavedModelId::Civitai { version } = id;
                            set_status.set(format!("Queuing {name}…"));
                            spawn_local(async move {
                                match api.cp_civitai(version.0).await {
                                    Ok(_) => {
                                        set_status.set(format!("Queued {name}"));
                                        bump_queue.update(|n| *n += 1);
                                    }
                                    Err(e) => set_status.set(format!("{name} failed: {e}")),
                                }
                            });
                        }
                    };
                    let forget = {
                        let api = api.clone();
                        let id = id.clone();
                        let name = name.clone();
                        move |ev: leptos::ev::MouseEvent| {
                            ev.stop_propagation();
                            let question = format!("Remove {name} from your saved models?");
                            if !window().confirm_with_message(&question).unwrap_or(false) {
                                return;
                            }
                            let api = api.clone();
                            let id = id.clone();
                            let name = name.clone();
                            spawn_local(async move {
                                match api.delete_saved_model(id.clone()).await {
                                    Ok(()) => {
                                        set_status.set(format!("Removed {name}"));
                                        update(Box::new(move |mut list| {
                                            list.retain(|m| m.id.sort_key() != id.sort_key());
                                            list
                                        }));
                                    }
                                    Err(e) => {
                                        set_status.set(format!("{name} was not removed: {e}"))
                                    }
                                }
                            });
                        }
                    };
                    let refamily = {
                        let api = api.clone();
                        let id = id.clone();
                        let name = name.clone();
                        move |ev: leptos::ev::MouseEvent| {
                            ev.stop_propagation();
                            let question = format!("Family of {name} (anima, ltx, …)");
                            let asked = window().prompt_with_message_and_default(&question, &family);
                            let Ok(Some(typed)) = asked else {
                                return;
                            };
                            let typed = typed.trim().to_lowercase();
                            if typed.is_empty() {
                                return;
                            }
                            let api = api.clone();
                            let id = id.clone();
                            let name = name.clone();
                            set_status.set(format!("Saving the family of {name}…"));
                            spawn_local(async move {
                                match api.add_saved_model(id, Some(typed)).await {
                                    Ok(model) => {
                                        set_status.set(format!("Saved the family of {name}"));
                                        update(Box::new(move |list| with_saved(list, model)));
                                    }
                                    Err(e) => set_status.set(format!("{name} was not changed: {e}")),
                                }
                            });
                        }
                    };
                    view! {
                        <li class="cmd pushable" title="Push to the queue" on:click=push>
                            <div class="cmd-main">
                                <span class="cmd-id">{name}</span>
                                <span class="cmd-prio">{meta}</span>
                            </div>
                            // its click is the row's: it is here to be seen, and tabbed to
                            <div class="cmd-actions">
                            <button class="peek-btn">"Queue"</button>
                            {page
                                .map(|page| {
                                    view! {
                                        <a
                                            class="peek-btn"
                                            href=page
                                            target="_blank"
                                            rel="noopener noreferrer"
                                            on:click=|ev| ev.stop_propagation()
                                        >
                                            "Civitai ↗"
                                        </a>
                                    }
                                })}
                            <button class="peek-btn" on:click=refamily>
                                "Family"
                            </button>
                            <button class="peek-btn cmd-del" title="Remove" on:click=forget>
                                "✕"
                            </button>
                            </div>
                        </li>
                    }
                })
                .collect_view()
        }
    };

    view! {
        <section class="panel">
            <header class="panel-head">
                <h2 class="panel-title">"Saved models"</h2>
                <span class="panel-prefix">"click to queue"</span>
                <button class="peek-btn panel-refresh" title="Refresh" on:click=move |_| load()>
                    "↻"
                </button>
            </header>

            {move || {
                let s = status.get();
                (!s.is_empty()).then(|| view! { <p class="panel-status">{s}</p> })
            }}

            <div class="panel-actions">
                <input
                    class="panel-input"
                    type="number"
                    min="1"
                    placeholder="Add by civitai version id"
                    prop:value=move || input.get()
                    on:input=move |ev| set_input.set(event_target_value(&ev))
                    on:keydown=add_on_key
                />
                <button class="ghost-btn" disabled=move || adding.get() on:click=move |_| add()>
                    "Save"
                </button>
            </div>

            {move || match models.get() {
                None => view! { <p class="muted panel-note">"Loading…"</p> }.into_any(),
                Some(Err(e)) => {
                    view! { <p class="auth-error">{format!("Failed to load: {e}")}</p> }.into_any()
                }
                Some(Ok(list)) => {
                    let (of, typed) = (category.get(), query.get());
                    let shown: Vec<SavedModel> = list
                        .into_iter()
                        .filter(|m| Category::of(&m.folder) == of
                                && matches_query(&format!("{} {}", title(m), m.name), &typed))
                        .collect();
                    if shown.is_empty() {
                        let none = if typed.trim().is_empty() {
                            format!("No {} saved yet.", of.label())
                        } else {
                            "No match.".to_string()
                        };
                        view! { <p class="muted panel-note">{none}</p> }.into_any()
                    } else {
                        view! { <ul class="item-list cmd-list">{rows(shown)}</ul> }.into_any()
                    }
                }
            }}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use pkg::civitai::typing::ModelCategory;

    use super::*;

    fn model(version: u32, name: &str) -> SavedModel {
        SavedModel {
            id: SavedModelId::Civitai {
                version: InferenceModelId(version),
            },
            name: name.into(),
            base_model: "Anima".into(),
            folder: ModelCategory::Loras,
            filename: None,
            family: None,
            page: None,
            size: None,
        }
    }

    #[test]
    fn only_a_positive_number_is_a_version() {
        assert_eq!(parse_version(" 12 ").unwrap().0, 12);
        for bad in ["", "0", "-1", "1.5", "abc"] {
            assert!(parse_version(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn saving_keeps_the_names_sorted_and_replaces_the_same_id() {
        let list = with_saved(vec![model(1, "b")], model(2, "A"));
        let list = with_saved(list, model(1, "c"));
        let names: Vec<&str> = list.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["A", "c"]);
    }

    #[test]
    fn an_entry_is_titled_and_sorted_by_its_file() {
        let mut filed = model(1, "a model");
        filed.filename = Some("z.safetensors".into());
        assert_eq!(title(&filed), "z.safetensors");
        assert_eq!(meta_text(&filed), "a model · loras · Anima · no family");
        let list = sorted(vec![filed, model(2, "m")]);
        assert_eq!(title(&list[0]), "m");
    }

    #[test]
    fn a_model_is_described_without_what_is_not_known() {
        assert_eq!(meta_text(&model(1, "a")), "loras · Anima · no family");
        let mut sized = model(1, "a");
        sized.size = Some(3 << 30);
        assert_eq!(meta_text(&sized), "loras · Anima · no family · 3.0 GiB");
    }
}

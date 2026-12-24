//! Saved recipes: what the form holds, under a name. Images and the host aren't part of one.

use std::time::Duration;

use domain::recipe::{Recipe, RecipeName};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlSelectElement;

use super::{keep, STREAM_KEY, THINK_KEY};
use crate::{api::recipe::RecipeApi, debounce::debounced};

/// How long "Saved" and the like stay up.
const DONE_FOR: Duration = Duration::from_secs(3);

/// The fields of the page that a recipe keeps.
#[derive(Clone, Copy)]
pub(super) struct Form {
    pub model: RwSignal<String>,
    pub system: RwSignal<String>,
    pub prompt: RwSignal<String>,
    pub think: RwSignal<bool>,
    pub stream: RwSignal<bool>,
    /// where the browser keeps the two prompts
    pub system_key: StoredValue<String>,
    pub prompt_key: StoredValue<String>,
}

impl Form {
    /// The recipe the fields would make, followed as they change.
    fn watched(self, name: RecipeName) -> Recipe {
        Recipe {
            name,
            model_name: self.model.get(),
            system_prompt: self.system.get(),
            user_prompt: self.prompt.get(),
            think: self.think.get(),
            stream: self.stream.get(),
        }
    }

    fn recipe(self, name: RecipeName) -> Recipe {
        Recipe {
            name,
            model_name: self.model.get_untracked(),
            system_prompt: self.system.get_untracked(),
            user_prompt: self.prompt.get_untracked(),
            think: self.think.get_untracked(),
            stream: self.stream.get_untracked(),
        }
    }

    fn fill(self, recipe: &Recipe) {
        self.model.try_set(recipe.model_name.clone());
        self.system_key
            .try_with_value(|key| keep(key, self.system, recipe.system_prompt.clone()));
        self.prompt_key
            .try_with_value(|key| keep(key, self.prompt, recipe.user_prompt.clone()));
        keep(THINK_KEY, self.think, recipe.think);
        keep(STREAM_KEY, self.stream, recipe.stream);
    }
}

/// Whether filling the form with another recipe would lose something: a change to the recipe
/// it was filled from, or, with none, a prompt that was typed.
fn unsaved(now: &Recipe, loaded: Option<&Recipe>) -> bool {
    match loaded {
        Some(loaded) => {
            let now = Recipe {
                name: loaded.name.clone(),
                ..now.clone()
            };
            now != *loaded
        }
        None => !now.system_prompt.is_empty() || !now.user_prompt.is_empty(),
    }
}

/// A name as it is typed, made one a recipe can have where that is obvious.
fn normalized(typed: &str) -> String {
    typed
        .chars()
        .map(|c| if c == ' ' { '_' } else { c })
        .flat_map(char::to_lowercase)
        .collect()
}

fn confirmed(question: &str) -> bool {
    window().confirm_with_message(question).unwrap_or(false)
}

/// Picks, saves and deletes recipes. `loaded` is the one the form was filled from.
#[component]
pub(super) fn RecipeBar(
    api: StoredValue<RecipeApi>,
    form: Form,
    loaded: RwSignal<Option<Recipe>>,
) -> impl IntoView {
    let names = RwSignal::new(Vec::<RecipeName>::new());
    // the dialog that names a new recipe
    let creating = RwSignal::new(false);
    let name = RwSignal::new(String::new());
    let name_error = RwSignal::new(None::<String>);
    let name_input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(input) = name_input.get() {
            // fails only for an element that can't take focus
            let _ = input.focus();
        }
    });
    // one request at a time, so that replies can't cross
    let busy = RwSignal::new(true);
    let error = RwSignal::new(None::<String>);
    let done = RwSignal::new(None::<String>);

    let expire_done = debounced(DONE_FOR, move || {
        done.try_set(None);
    });
    let say = move |what: String| {
        // `None` means the page is still there
        if done.try_set(Some(what)).is_none() {
            expire_done();
        }
    };
    // whether the form has moved on from the loaded recipe
    let edited = Memo::new(move |_| {
        loaded.with(|l| {
            l.as_ref()
                .is_some_and(|l| unsaved(&form.watched(l.name.clone()), Some(l)))
        })
    });

    let start = move || {
        busy.set(true);
        error.set(None);
        done.set(None);
    };
    let fail = move |what: &str, e: domain::errors::DomainError| {
        error.try_set(Some(format!("Failed to {what}: {e}")));
    };
    let list = move || async move {
        match api.get_value().list().await {
            Ok(listed) => {
                names.try_set(listed);
            }
            Err(e) => fail("list the recipes", e),
        }
    };
    let refresh = move || {
        start();
        spawn_local(async move {
            list().await;
            busy.try_set(false);
        });
    };
    refresh();

    let on_pick = move |ev: leptos::ev::Event| {
        let Some(select) = ev
            .target()
            .and_then(|t| t.dyn_into::<HtmlSelectElement>().ok())
        else {
            return;
        };
        let picked = RecipeName::try_from(select.value()).ok();
        let before = loaded.get_untracked();
        let Some(picked) = picked else {
            // none: the form stays as it is
            loaded.set(None);
            error.set(None);
            done.set(None);
            return;
        };
        let now = form.recipe(picked.clone());
        if unsaved(&now, before.as_ref())
            && !confirmed(&format!(
                "Load {picked}? What you changed in the form will be lost."
            ))
        {
            // back to what the list showed
            select.set_value(&before.map(|r| r.name.0).unwrap_or_default());
            return;
        }
        start();
        spawn_local(async move {
            match api.get_value().read(picked).await {
                Ok(recipe) => {
                    form.fill(&recipe);
                    loaded.try_set(Some(recipe));
                }
                Err(e) => {
                    fail("load the recipe", e);
                    // the list showed the one that didn't load
                    let kept = loaded.try_get_untracked().flatten();
                    select.set_value(&kept.map(|r| r.name.0).unwrap_or_default());
                }
            }
            busy.try_set(false);
        });
    };

    // writes a recipe that was checked, and makes it the loaded one
    let write = move |recipe: Recipe| {
        start();
        spawn_local(async move {
            match api.get_value().write(recipe.clone()).await {
                Ok(()) => {
                    say(format!("Saved {}", recipe.name));
                    loaded.try_set(Some(recipe));
                    creating.try_set(false);
                    list().await;
                }
                Err(e) => {
                    fail("save the recipe", e);
                }
            }
            busy.try_set(false);
        });
    };
    let open_new = move || {
        name.set(String::new());
        name_error.set(None);
        error.set(None);
        done.set(None);
        creating.set(true);
    };
    // the dialog's: the form under a new name
    let create = move || {
        if busy.get_untracked() {
            return;
        }
        name_error.set(None);
        let recipe = match RecipeName::try_from(name.get_untracked().trim().to_string()) {
            Ok(valid) => form.recipe(valid),
            Err(e) => {
                name_error.set(Some(e.to_string()));
                return;
            }
        };
        // the server checks the same: this tells before the trip
        if let Err(e) = recipe.validate() {
            name_error.set(Some(e.to_string()));
            return;
        }
        write(recipe);
    };
    // what is wrong with the name, once one is typed
    let name_problem = move || {
        let typed = name.with(|n| n.trim().to_string());
        if typed.is_empty() {
            return None;
        }
        RecipeName::try_from(typed).err().map(|e| e.to_string())
    };
    let replaces =
        move || names.with(|names| names.iter().any(|n| name.with(|typed| n.0 == typed.trim())));
    let revert = move |_| {
        if let Some(recipe) = loaded.get_untracked() {
            form.fill(&recipe);
        }
    };

    // the form over the loaded recipe, or a new one when none is
    let save = move || {
        // Ctrl+S gets here whether or not the button can be clicked
        if busy.get_untracked() || creating.get_untracked() {
            return;
        }
        let Some(name) = loaded.get_untracked().map(|r| r.name) else {
            open_new();
            return;
        };
        error.set(None);
        done.set(None);
        let recipe = form.recipe(name);
        if let Err(e) = recipe.validate() {
            error.set(Some(e.to_string()));
            return;
        }
        write(recipe);
    };

    // Ctrl+S (⌘+S) saves from anywhere on the page, in place of the browser's own saving
    let keys = window_event_listener(leptos::ev::keydown, move |ev| {
        if (ev.ctrl_key() || ev.meta_key()) && ev.key().eq_ignore_ascii_case("s") {
            ev.prevent_default();
            save();
        }
    });
    on_cleanup(move || keys.remove());

    let delete = move |_| {
        let Some(gone) = loaded.get_untracked().map(|r| r.name) else {
            return;
        };
        if !confirmed(&format!("Delete the recipe {gone}?")) {
            return;
        }
        start();
        spawn_local(async move {
            match api.get_value().delete(gone.clone()).await {
                Ok(()) => {
                    say(format!("Deleted {gone}"));
                    loaded.try_set(None);
                    names.try_update(|names| names.retain(|n| n != &gone));
                }
                Err(e) => fail("delete the recipe", e),
            }
            busy.try_set(false);
        });
    };

    let is_loaded = move |n: &RecipeName| loaded.with(|l| l.as_ref().is_some_and(|r| r.name == *n));

    let on_dialog_key = move |ev: leptos::ev::KeyboardEvent| match ev.key().as_str() {
        "Escape" => creating.set(false),
        "Enter" => {
            ev.prevent_default();
            // Ctrl+Enter would otherwise send the prompt behind the dialog
            ev.stop_propagation();
            create();
        }
        _ => {}
    };

    view! {
        <div class="ollama-recipe-card">
            <div class="ollama-row ollama-output-head">
                <span class="field-label">"Recipe"</span>
                <span class="ollama-row">
                    {move || done.get().map(|d| view! { <span class="muted">{d}</span> })}
                    <Show when=move || edited.get()>
                        <span class="tag unsaved">"Unsaved changes"</span>
                        <button class="link-btn" disabled=move || busy.get() on:click=revert>
                            "Discard"
                        </button>
                    </Show>
                </span>
            </div>
            <div class="ollama-row ollama-recipes">
                <select
                    class="panel-input"
                    aria-label="Saved recipes"
                    disabled=move || busy.get()
                    on:change=on_pick
                >
                    <option value="" prop:selected=move || loaded.with(Option::is_none)>
                        {move || {
                            if busy.get() && names.with(Vec::is_empty) {
                                "Loading recipes…"
                            } else if names.with(Vec::is_empty) {
                                "No saved recipes yet"
                            } else {
                                "Choose a recipe…"
                            }
                        }}
                    </option>
                    <For
                        each=move || names.get()
                        key=|n| n.clone()
                        children=move |n| {
                            let value = n.to_string();
                            let label = n.to_string();
                            view! {
                                <option value=value prop:selected=move || is_loaded(&n)>
                                    {label}
                                </option>
                            }
                        }
                    />
                </select>
                <button
                    class="ghost-btn"
                    title="Reload the list"
                    aria-label="Reload the list"
                    disabled=move || busy.get()
                    on:click=move |_| refresh()
                >
                    "↻"
                </button>
                <Show when=move || loaded.with(Option::is_some)>
                    <button
                        class="primary-btn"
                        title="Ctrl+S"
                        disabled=move || busy.get() || !edited.get()
                        on:click=move |_| save()
                    >
                        "Save"
                    </button>
                </Show>
                <button class="ghost-btn" disabled=move || busy.get() on:click=move |_| open_new()>
                    "Save as new…"
                </button>
                <Show when=move || loaded.with(Option::is_some)>
                    <button class="ghost-btn danger" disabled=move || busy.get() on:click=delete>
                        "Delete"
                    </button>
                </Show>
            </div>
            {move || error.get().map(|e| view! { <p class="auth-error">{e}</p> })}
        </div>
        <Show when=move || creating.get()>
            <div class="modal-scrim" on:click=move |_| creating.set(false)>
                <div
                    class="saveas"
                    role="dialog"
                    aria-label="Save as a new recipe"
                    on:click=|ev| ev.stop_propagation()
                    on:keydown=on_dialog_key
                >
                    <div class="modal-head">
                        <span class="modal-title">"Save as a new recipe"</span>
                        <button
                            class="ghost-btn"
                            title="Close (Esc)"
                            on:click=move |_| creating.set(false)
                        >
                            "✕"
                        </button>
                    </div>
                    <div class="modal-body saveas-body">
                        <p class="muted">
                            "Keeps the model, both prompts, Think and Stream. Not the image or the host."
                        </p>
                        <label class="field-label">"Name"</label>
                        <input
                            class="panel-input"
                            node_ref=name_input
                            placeholder="e.g. image_caption"
                            prop:value=move || name.get()
                            on:input=move |ev| {
                                name_error.set(None);
                                name.set(normalized(&event_target_value(&ev)));
                            }
                        />
                        {move || {
                            name_problem()
                                .or_else(|| name_error.get())
                                .or_else(|| error.get())
                                .map(|e| view! { <p class="auth-error">{e}</p> })
                        }}
                        <Show when=replaces>
                            <p class="field-error">"A recipe has this name: it will be replaced."</p>
                        </Show>
                        <div class="saveas-actions">
                            <button class="ghost-btn" on:click=move |_| creating.set(false)>
                                "Cancel"
                            </button>
                            <button
                                class="primary-btn"
                                title="Enter"
                                disabled=move || {
                                    busy.get() || name.with(|n| n.trim().is_empty())
                                        || name_problem().is_some()
                                }
                                on:click=move |_| create()
                            >
                                {move || if replaces() { "Replace" } else { "Save" }}
                            </button>
                        </div>
                    </div>
                </div>
            </div>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use domain::recipe::{Recipe, RecipeName};

    use super::{normalized, unsaved};

    #[test]
    fn a_typed_name_is_made_one_a_recipe_can_have() {
        assert_eq!(normalized("My Recipe-2"), "my_recipe-2");
    }

    fn recipe(name: &str, prompt: &str) -> Recipe {
        Recipe {
            name: RecipeName(name.into()),
            model_name: "m".into(),
            system_prompt: String::new(),
            user_prompt: prompt.into(),
            think: false,
            stream: false,
        }
    }

    #[test]
    fn only_what_would_be_lost_is_unsaved() {
        let loaded = recipe("a", "hi");
        // the name of the one about to be loaded doesn't count
        assert!(!unsaved(&recipe("b", "hi"), Some(&loaded)));
        assert!(unsaved(&recipe("b", "hello"), Some(&loaded)));
        assert!(unsaved(&recipe("b", "hi"), None));
        assert!(!unsaved(&recipe("b", ""), None));
    }
}

//! The dialog that names a storyline: "Save as" keeps a copy of the open one, "New" starts
//! a blank one. Either way it asks for a theme (an existing one, or a new one), a name
//! and a kind.

use domain::storyboard::{storyline::StorylineType, workflow::KindedName};
use leptos::prelude::*;

use super::{
    library::{new_id, Library},
    Doc,
};

/// The value of the theme dropdown's entry for a theme that doesn't exist yet. No theme can
/// be called that: they are letters, digits, `_` and `-`.
const NEW_THEME: &str = "+";

/// A name without its kind: `v1` of `v1.t2i`.
fn base_of(name: &KindedName) -> String {
    name.0
        .rsplit_once('.')
        .map_or(name.0.clone(), |(base, _)| base.to_string())
}

/// What is typed into a theme or name box, made into what they are made of: lowercase, and
/// `-` for a space.
fn normalized(typed: &str) -> String {
    typed
        .chars()
        .map(|c| if c == ' ' { '-' } else { c })
        .flat_map(char::to_lowercase)
        .collect()
}

fn kind_label(tipe: StorylineType) -> &'static str {
    match tipe {
        StorylineType::T2I => "t2i",
        StorylineType::I2V => "i2v",
    }
}

/// Opens when `open` is set. With a `doc` it saves a copy of that storyline, starting from its
/// theme, name and kind; without one it starts a blank storyline.
#[component]
pub(super) fn StoryDialog(
    doc: Option<RwSignal<Doc>>,
    library: Library,
    open: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <Show when=move || open.get()>
            <StoryDialogForm doc library open />
        </Show>
    }
}

#[component]
fn StoryDialogForm(
    doc: Option<RwSignal<Doc>>,
    library: Library,
    open: RwSignal<bool>,
) -> impl IntoView {
    let source = doc.map(|doc| doc.with_untracked(|d| (d.storyline.id.clone(), d.storyline.tipe)));
    let current_tipe = source.as_ref().map(|(_, tipe)| *tipe);
    let themes = untrack(|| library.themes());
    // the theme of the open storyline or the one on show, else the first; a new one if
    // there is none yet
    let first_theme = source
        .as_ref()
        .map(|(id, _)| id.theme.clone())
        .or_else(|| untrack(|| library.theme.get()))
        .or_else(|| themes.first().cloned())
        .map_or(NEW_THEME.to_string(), |theme| theme.0);
    let theme = RwSignal::new(first_theme);
    let new_theme = RwSignal::new(String::new());
    let name = RwSignal::new(
        source
            .as_ref()
            .map(|(id, _)| base_of(&id.name))
            .unwrap_or_default(),
    );
    let tipe = RwSignal::new(current_tipe.unwrap_or(StorylineType::T2I));
    let error = RwSignal::new(None::<String>);

    let name_input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(input) = name_input.get() {
            // fails only for an element that can't take focus
            let _ = input.focus();
            input.select();
        }
    });

    // `theme/name` as typed so far
    let typed = move || {
        let theme = match theme.get() {
            chosen if chosen == NEW_THEME => new_theme.get(),
            chosen => chosen,
        };
        format!("{}/{}", theme.trim(), name.get().trim())
    };
    // what it would be called, or what is wrong with it. Nothing is said before a name is typed.
    let preview = move || {
        if name.with(|n| n.trim().is_empty()) {
            return None;
        }
        Some(new_id(&typed(), None, tipe.get()))
    };

    let submit = move || {
        let input = typed();
        let outcome = match doc {
            Some(doc) => library.save_as(doc, &input, tipe.get_untracked()),
            None => library.create(&input, tipe.get_untracked()),
        };
        match outcome {
            Ok(()) => open.set(false),
            Err(problem) => error.set(Some(problem)),
        }
    };
    let on_key = move |ev: leptos::ev::KeyboardEvent| match ev.key().as_str() {
        "Escape" => open.set(false),
        "Enter" => {
            ev.prevent_default();
            submit();
        }
        _ => {}
    };
    let converts = move || current_tipe.is_some_and(|current| current != tipe.get());
    let title = if doc.is_some() {
        "Save as"
    } else {
        "New storyline"
    };

    view! {
        <div class="modal-scrim" on:click=move |_| open.set(false)>
            <div
                class="saveas"
                role="dialog"
                aria-label=title
                on:click=|ev| ev.stop_propagation()
                on:keydown=on_key
            >
                <div class="modal-head">
                    <span class="modal-title">{title}</span>
                    <button class="ghost-btn" title="Close (Esc)" on:click=move |_| open.set(false)>
                        "✕"
                    </button>
                </div>
                <div class="modal-body saveas-body">
                    {move || error.get().map(|e| view! { <p class="auth-error">{e}</p> })}

                    <label class="field-label">"Theme"</label>
                    <select
                        class="panel-input"
                        on:change=move |ev| theme.set(event_target_value(&ev))
                    >
                        {themes
                            .into_iter()
                            .map(|option| {
                                let this = option.0.clone();
                                let label = option.0.clone();
                                view! {
                                    <option value=option.0 prop:selected=move || theme.get() == this>
                                        {label}
                                    </option>
                                }
                            })
                            .collect_view()}
                        <option value=NEW_THEME prop:selected=move || theme.get() == NEW_THEME>
                            "+ new theme…"
                        </option>
                    </select>
                    <Show when=move || theme.get() == NEW_THEME>
                        <input
                            class="panel-input"
                            placeholder="new theme"
                            prop:value=move || new_theme.get()
                            on:input=move |ev| new_theme.set(normalized(&event_target_value(&ev)))
                        />
                    </Show>

                    <label class="field-label">"Name"</label>
                    <input
                        class="panel-input"
                        node_ref=name_input
                        prop:value=move || name.get()
                        on:input=move |ev| name.set(normalized(&event_target_value(&ev)))
                    />

                    <label class="field-label">"Kind"</label>
                    <select
                        class="panel-input"
                        on:change=move |ev| {
                            tipe
                                .set(
                                    if event_target_value(&ev) == "i2v" {
                                        StorylineType::I2V
                                    } else {
                                        StorylineType::T2I
                                    },
                                )
                        }
                    >
                        {[StorylineType::T2I, StorylineType::I2V]
                            .map(|option| {
                                view! {
                                    <option
                                        value=kind_label(option)
                                        prop:selected=move || tipe.get() == option
                                    >
                                        {kind_label(option)}
                                    </option>
                                }
                            })}
                    </select>
                    {move || {
                        converts()
                            .then(|| {
                                view! {
                                    <p class="muted">
                                        "Another kind starts the copy with that kind's default scene parameters and no workflow."
                                    </p>
                                }
                            })
                    }}

                    {move || {
                        preview()
                            .map(|made| match made {
                                Ok(id) => view! { <p class="muted">"→ " {id.to_string()}</p> }.into_any(),
                                Err(why) => view! { <p class="auth-error">{why}</p> }.into_any(),
                            })
                    }}

                    <div class="saveas-actions">
                        <button class="ghost-btn" on:click=move |_| open.set(false)>
                            "Cancel"
                        </button>
                        <button class="ghost-btn" on:click=move |_| submit()>
                            {if doc.is_some() { "Save" } else { "Create" }}
                        </button>
                    </div>
                </div>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::normalized;

    #[test]
    fn typing_is_made_lowercase_with_dashes_for_spaces() {
        assert_eq!(normalized("Beach Day"), "beach-day");
        assert_eq!(normalized("v1_ok-2"), "v1_ok-2");
        // anything else is left for the rules to refuse, not silently dropped
        assert_eq!(normalized("a/b."), "a/b.");
    }
}

//! "Save as": keeps a copy of the open storyline under another theme, name or kind.

use domain::storyboard::{storyline::StorylineType, workflow::KindedName};
use leptos::prelude::*;

use super::{library::Library, Doc};

/// The value of the theme dropdown's entry for a theme that doesn't exist yet. No theme can
/// be called that: they are letters, digits, `_` and `-`.
const NEW_THEME: &str = "+";

/// A name without its kind: `v1` of `v1.t2i`.
fn base_of(name: &KindedName) -> String {
    name.0
        .rsplit_once('.')
        .map_or(name.0.clone(), |(base, _)| base.to_string())
}

fn kind_label(tipe: StorylineType) -> &'static str {
    match tipe {
        StorylineType::T2I => "t2i",
        StorylineType::I2V => "i2v",
    }
}

/// Opens when `open` is set, with the fields starting from the open storyline's.
#[component]
pub(super) fn SaveAs(doc: RwSignal<Doc>, library: Library, open: RwSignal<bool>) -> impl IntoView {
    view! {
        <Show when=move || open.get()>
            <SaveAsForm doc library open />
        </Show>
    }
}

#[component]
fn SaveAsForm(doc: RwSignal<Doc>, library: Library, open: RwSignal<bool>) -> impl IntoView {
    let (current, current_tipe) =
        doc.with_untracked(|d| (d.storyline.id.clone(), d.storyline.tipe));
    let theme = RwSignal::new(current.theme.0.clone());
    let new_theme = RwSignal::new(String::new());
    let name = RwSignal::new(base_of(&current.name));
    let tipe = RwSignal::new(current_tipe);
    let error = RwSignal::new(None::<String>);

    let name_input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(input) = name_input.get() {
            // fails only for an element that can't take focus
            let _ = input.focus();
            input.select();
        }
    });

    let submit = move || {
        let theme = match theme.get_untracked() {
            chosen if chosen == NEW_THEME => new_theme.get_untracked(),
            chosen => chosen,
        };
        let input = format!("{}/{}", theme.trim(), name.get_untracked().trim());
        match library.save_as(doc, &input, tipe.get_untracked()) {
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
    let converts = move || tipe.get() != current_tipe;

    view! {
        <div class="modal-scrim" on:click=move |_| open.set(false)>
            <div
                class="saveas"
                role="dialog"
                aria-label="Save as"
                on:click=|ev| ev.stop_propagation()
                on:keydown=on_key
            >
                <div class="modal-head">
                    <span class="modal-title">"Save as"</span>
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
                        <For
                            each=move || library.themes()
                            key=|theme| theme.clone()
                            children=move |option| {
                                let this = option.0.clone();
                                let label = option.0.clone();
                                view! {
                                    <option
                                        value=option.0
                                        prop:selected=move || theme.get() == this
                                    >
                                        {label}
                                    </option>
                                }
                            }
                        />
                        <option value=NEW_THEME prop:selected=move || theme.get() == NEW_THEME>
                            "+ new theme…"
                        </option>
                    </select>
                    <Show when=move || theme.get() == NEW_THEME>
                        <input
                            class="panel-input"
                            placeholder="new theme"
                            prop:value=move || new_theme.get()
                            on:input=move |ev| new_theme.set(event_target_value(&ev))
                        />
                    </Show>

                    <label class="field-label">"Name"</label>
                    <input
                        class="panel-input"
                        node_ref=name_input
                        prop:value=move || name.get()
                        on:input=move |ev| name.set(event_target_value(&ev))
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

                    <div class="saveas-actions">
                        <button class="ghost-btn" on:click=move |_| open.set(false)>
                            "Cancel"
                        </button>
                        <button class="ghost-btn" on:click=move |_| submit()>
                            "Save"
                        </button>
                    </div>
                </div>
            </div>
        </div>
    }
}

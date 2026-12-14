//! A box of tags: type to filter the choices, pick from the dropdown.

use leptos::prelude::*;

/// The choices not yet taken whose label contains `typed`, ignoring case.
fn matching(
    options: &[String],
    taken: &[String],
    typed: &str,
    label: fn(&str) -> &str,
) -> Vec<String> {
    let typed = typed.trim().to_lowercase();
    options
        .iter()
        .filter(|o| !taken.contains(o) && label(o).to_lowercase().contains(&typed))
        .cloned()
        .collect()
}

/// `tags` in the order they were added, at most `max` of them, each one of
/// `options`. `label` is how a value is shown.
#[component]
pub fn TagInput(
    tags: Signal<Vec<String>>,
    options: Signal<Vec<String>>,
    label: fn(&str) -> &str,
    max: usize,
    on_change: Callback<Vec<String>>,
) -> impl IntoView {
    let typed = RwSignal::new(String::new());
    let open = RwSignal::new(false);
    // the choice Enter takes
    let highlighted = RwSignal::new(0_usize);
    let choices = Memo::new(move |_| {
        options.with(|o| tags.with(|t| typed.with(|x| matching(o, t, x, label))))
    });
    let full = move || tags.with(Vec::len) >= max;

    let add = move |value: String| {
        let mut next = tags.get_untracked();
        if next.len() < max && !next.contains(&value) {
            next.push(value);
            on_change.run(next);
        }
        typed.set(String::new());
        highlighted.set(0);
    };
    let remove = move |value: &str| {
        let mut next = tags.get_untracked();
        next.retain(|t| t != value);
        on_change.run(next);
    };

    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        // Ctrl shortcuts belong to whatever is around this box
        if ev.ctrl_key() || ev.alt_key() || ev.meta_key() {
            return;
        }
        let last = choices.with_untracked(|c| c.len().saturating_sub(1));
        match ev.key().as_str() {
            "ArrowDown" => {
                open.set(true);
                highlighted.update(|i| *i = (*i + 1).min(last));
            }
            "ArrowUp" => highlighted.update(|i| *i = i.saturating_sub(1)),
            "Enter" => {
                let choice =
                    choices.with_untracked(|c| c.get(highlighted.get_untracked()).cloned());
                if let Some(choice) = choice.filter(|_| open.get_untracked()) {
                    add(choice);
                }
            }
            "Escape" => open.set(false),
            "Backspace" if typed.with_untracked(String::is_empty) => {
                if let Some(value) = tags.with_untracked(|t| t.last().cloned()) {
                    remove(&value);
                }
            }
            _ => return,
        }
        ev.prevent_default();
    };

    // keeps the focus in the box while the list or a tag is clicked
    let keep_focus = |ev: leptos::ev::MouseEvent| ev.prevent_default();

    let tag_view = move |value: String| {
        let shown = label(&value).to_string();
        view! {
            <span class="tag-chip">
                {shown}
                <button
                    type="button"
                    title="Remove"
                    on:mousedown=keep_focus
                    on:click=move |_| remove(&value)
                >
                    "✕"
                </button>
            </span>
        }
    };
    let choice_view = move |(at, value): (usize, String)| {
        let shown = label(&value).to_string();
        view! {
            <li
                role="option"
                class:active=move || highlighted.get() == at
                on:mouseenter=move |_| highlighted.set(at)
                on:click=move |_| add(value.clone())
            >
                {shown}
            </li>
        }
    };

    view! {
        <div class="tag-input">
            <div class="panel-input tag-box">
                {move || tags.get().into_iter().map(tag_view).collect_view()}
                <input
                    type="text"
                    role="combobox"
                    placeholder=move || if full() { "no more can be added" } else { "add…" }
                    prop:value=move || typed.get()
                    disabled=full
                    on:focus=move |_| open.set(true)
                    on:click=move |_| open.set(true)
                    on:blur=move |_| open.set(false)
                    on:input=move |ev| {
                        typed.set(event_target_value(&ev));
                        highlighted.set(0);
                        open.set(true);
                    }
                    on:keydown=on_key
                />
            </div>
            <Show when=move || { open.get() && !full() && !choices.with(Vec::is_empty) }>
                <ul class="tag-options" role="listbox" on:mousedown=keep_focus>
                    {move || choices.get().into_iter().enumerate().map(choice_view).collect_view()}
                </ul>
            </Show>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::matching;

    #[test]
    fn choices_are_filtered_by_label_and_leave_out_the_taken() {
        fn label(value: &str) -> &str {
            value.strip_suffix(".safetensors").unwrap_or(value)
        }
        let options: Vec<String> = ["Ink.safetensors", "inkwash.safetensors", "oil.safetensors"]
            .map(String::from)
            .to_vec();
        let taken = vec!["Ink.safetensors".to_string()];
        assert_eq!(
            matching(&options, &taken, " INK ", label),
            ["inkwash.safetensors"]
        );
        // the extension isn't part of the label
        assert!(matching(&options, &[], "safe", label).is_empty());
        assert_eq!(matching(&options, &taken, "", label).len(), 2);
    }
}

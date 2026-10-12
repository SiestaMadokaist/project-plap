use leptos::prelude::*;
use web_sys::HtmlInputElement;

/// Parses a whole number of at least 1. `None` if it isn't one, or doesn't fit
/// an `i32`.
pub fn positive(text: &str) -> Option<u32> {
    let value: u32 = text.trim().parse().ok()?;
    (value > 0 && i32::try_from(value).is_ok()).then_some(value)
}

/// A labelled number box that reports a value once it's committed (Enter or
/// leaving the box). `parse` validates and may adjust what was typed.
#[component]
pub fn NumberInput(
    label: &'static str,
    value: Signal<u32>,
    parse: fn(&str) -> Option<u32>,
    #[prop(default = 1)] step: u32,
    on_commit: Callback<u32>,
) -> impl IntoView {
    let on_change = move |ev: leptos::ev::Event| {
        let input: HtmlInputElement = event_target(&ev);
        // an invalid entry goes back to the previous value
        let next = parse(&input.value()).unwrap_or_else(|| value.get_untracked());
        // written directly: if `next` equals the previous value, the typed text
        // would otherwise stay in the box
        input.set_value(&next.to_string());
        on_commit.run(next);
    };

    view! {
        <label class="number-input">
            <span class="field-label">{label}</span>
            <input
                class="panel-input"
                type="number"
                min=step
                step=step
                prop:value=move || value.get().to_string()
                on:change=on_change
            />
        </label>
    }
}

#[cfg(test)]
mod tests {
    use super::positive;

    #[test]
    fn accepts_whole_numbers_from_one() {
        assert_eq!(positive("1"), Some(1));
        assert_eq!(positive(" 24 "), Some(24));
    }

    #[test]
    fn rejects_everything_else() {
        for text in ["", "0", "-1", "1.5", "abc", "2147483648"] {
            assert_eq!(positive(text), None, "{text:?}");
        }
    }
}

use leptos::prelude::*;
use web_sys::HtmlInputElement;

/// Both sides of a size are multiples of this.
const SIZE_STEP: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    fn swapped(self) -> Size {
        Size {
            width: self.height,
            height: self.width,
        }
    }
}

/// Parses `text` and rounds it up to a multiple of [`SIZE_STEP`], at least one
/// step. `None` if it isn't a whole number or is too large.
fn snap(text: &str) -> Option<u32> {
    let value: u32 = text.trim().parse().ok()?;
    value.max(1).checked_next_multiple_of(SIZE_STEP)
}

/// Width × height inputs with a button between them that swaps the two. A typed
/// value is rounded once it's committed (Enter or leaving the box).
#[component]
pub fn SizeInput(size: RwSignal<Size>) -> impl IntoView {
    view! {
        <div class="size-input">
            <SideInput
                label="Width"
                value=Signal::derive(move || size.get().width)
                on_commit=Callback::new(move |width| size.update(|s| s.width = width))
            />
            <button
                class="peek-btn"
                title="Swap width and height"
                on:click=move |_| size.update(|s| *s = s.swapped())
            >
                "⇄"
            </button>
            <SideInput
                label="Height"
                value=Signal::derive(move || size.get().height)
                on_commit=Callback::new(move |height| size.update(|s| s.height = height))
            />
        </div>
    }
}

#[component]
fn SideInput(label: &'static str, value: Signal<u32>, on_commit: Callback<u32>) -> impl IntoView {
    let on_change = move |ev: leptos::ev::Event| {
        let input: HtmlInputElement = event_target(&ev);
        // an invalid entry goes back to the previous value
        let next = snap(&input.value()).unwrap_or_else(|| value.get_untracked());
        // written directly: if `next` equals the previous value, the typed text
        // would otherwise stay in the box
        input.set_value(&next.to_string());
        on_commit.run(next);
    };

    view! {
        <label class="size-side">
            <span class="field-label">{label}</span>
            <input
                class="panel-input"
                type="number"
                min=SIZE_STEP
                step=SIZE_STEP
                prop:value=move || value.get().to_string()
                on:change=on_change
            />
        </label>
    }
}

#[cfg(test)]
mod tests {
    use super::snap;

    #[test]
    fn rounds_up_to_the_next_step() {
        assert_eq!(snap("1000"), Some(1008));
        assert_eq!(snap("1009"), Some(1024));
        assert_eq!(snap("17"), Some(32));
    }

    #[test]
    fn keeps_exact_multiples() {
        assert_eq!(snap("16"), Some(16));
        assert_eq!(snap("800"), Some(800));
        assert_eq!(snap(" 1008 "), Some(1008));
    }

    #[test]
    fn zero_becomes_one_step() {
        assert_eq!(snap("0"), Some(16));
    }

    #[test]
    fn rejects_what_is_not_a_size() {
        for text in ["", "abc", "-16", "12.5", "4294967295"] {
            assert_eq!(snap(text), None, "{text:?}");
        }
    }
}

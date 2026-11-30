use leptos::prelude::*;

use super::number_input::NumberInput;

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
    value
        .max(1)
        .checked_next_multiple_of(SIZE_STEP)
        // sizes are stored as `i32`
        .filter(|v| i32::try_from(*v).is_ok())
}

/// Width × height inputs with a button between them that swaps the two. A typed
/// value is rounded once it's committed (Enter or leaving the box).
#[component]
pub fn SizeInput(size: Signal<Size>, on_commit: Callback<Size>) -> impl IntoView {
    let width = Signal::derive(move || size.get().width);
    let height = Signal::derive(move || size.get().height);
    let on_width = Callback::new(move |width| {
        on_commit.run(Size {
            width,
            ..size.get_untracked()
        })
    });
    let on_height = Callback::new(move |height| {
        on_commit.run(Size {
            height,
            ..size.get_untracked()
        })
    });

    view! {
        <div class="size-input">
            <NumberInput
                label="Width"
                value=width
                parse=snap
                step=SIZE_STEP
                on_commit=on_width
            />
            <button
                class="peek-btn"
                title="Swap width and height"
                on:click=move |_| on_commit.run(size.get_untracked().swapped())
            >
                "⇄"
            </button>
            <NumberInput
                label="Height"
                value=height
                parse=snap
                step=SIZE_STEP
                on_commit=on_height
            />
        </div>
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

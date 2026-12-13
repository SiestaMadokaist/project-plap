use leptos::prelude::*;
use pkg::types::{
    range::RangeSlice,
    unit::{Index1, INDEX_FIRST},
};
use web_sys::HtmlInputElement;

/// One slider with two handles picking a range of 1-based positions, up to
/// `max`. The handles can meet but not pass each other.
#[component]
pub fn RangeSlider(
    max: Signal<i32>,
    value: Signal<RangeSlice>,
    on_change: Callback<RangeSlice>,
) -> impl IntoView {
    let from = move || value.get().from().0;
    let to = move || value.get().to().0;

    // two native sliders on top of each other, with only their handles clickable
    let on_from = move |ev: leptos::ev::Event| {
        let end = value.get_untracked().to();
        if let Some(start) = read_clamped(&ev, |at| at.min(end)) {
            on_change.run(RangeSlice::new(start, end));
        }
    };
    let on_to = move |ev: leptos::ev::Event| {
        let start = value.get_untracked().from();
        if let Some(end) = read_clamped(&ev, |at| at.max(start)) {
            on_change.run(RangeSlice::new(start, end));
        }
    };

    // where a handle sits, from 0 to 1
    let fraction = move |at: i32| {
        let steps = (max.get() - INDEX_FIRST.0).max(1);
        f64::from(at - INDEX_FIRST.0) / f64::from(steps)
    };

    // when both handles are at the far end, only the first one can move
    let first_on_top = move || fraction(from()) > 0.5;

    view! {
        <div class="range-slider">
            <div class="range-track"></div>
            <div
                class="range-fill"
                style:--from=move || fraction(from()).to_string()
                style:--to=move || fraction(to()).to_string()
            ></div>
            <input
                type="range"
                aria-label="First"
                class:on-top=first_on_top
                min=INDEX_FIRST.0
                max=move || max.get()
                prop:value=move || from().to_string()
                on:input=on_from
            />
            <input
                type="range"
                aria-label="Last"
                min=INDEX_FIRST.0
                max=move || max.get()
                prop:value=move || to().to_string()
                on:input=on_to
            />
        </div>
    }
}

/// The position the handle was dragged to, held back by `clamp`. The handle is
/// moved back too, since an unchanged value wouldn't be written to it again.
fn read_clamped(ev: &leptos::ev::Event, clamp: impl Fn(Index1) -> Index1) -> Option<Index1> {
    let input: HtmlInputElement = event_target(ev);
    let at = clamp(Index1(input.value().parse().ok()?));
    input.set_value(&at.0.to_string());
    Some(at)
}

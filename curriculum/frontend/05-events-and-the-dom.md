# 05 — Events & the DOM

## Event handlers are your route handlers

```rust
<button on:click=move |_| set_reload.update(|n| *n += 1)>"↻"</button>
```

`on:<event>=closure` attaches a listener. The closure receives the browser event,
typed (`ev::MouseEvent`, `ev::KeyboardEvent`, `ev::DragEvent`, ...). The handler's
job is almost always one thing: **turn the event into a state change.** It writes
signals, and the views that read those signals take care of the rest.

That's the same discipline as a thin route handler that parses the request and
calls a usecase. The handler shouldn't touch the DOM directly unless it must
(there's one case below).

## Reading input values

```rust
// src/pages/templates.rs (Templates): a controlled text input
<input
    prop:value=move || new_name.get()                         // state → DOM
    on:input=move |ev| new_name.set(event_target_value(&ev))  // DOM → state
/>
```

This is a **controlled input**. The signal is the source of truth, and the DOM
reflects it. `event_target_value(&ev)` is a Leptos helper for
`ev.target().value()`.

### `prop:value` vs `value`

`value="x"` sets the HTML **attribute**, which is only the *initial* value. Once the
user has typed, the browser ignores later changes to the attribute. `prop:value`
sets the live DOM **property** (`input.value = ...`), which is what you see. For
inputs, checkboxes (`prop:checked`) and `<option>` (`prop:selected`, `outputs.rs:271`),
you almost always want `prop:`.

## `on:input` vs `on:change`

- `on:input` fires on every keystroke.
- `on:change` fires on *commit*: Enter, blur, or picking from a dropdown.

`NumberInput` (`components/number_input.rs`) uses `on:change` on purpose, so the
value is validated once the user is done typing instead of fighting them
mid-number:

```rust
let on_change = move |ev: leptos::ev::Event| {
    let input: HtmlInputElement = event_target(&ev);
    let next = parse(&input.value()).unwrap_or_else(|| value.get_untracked());
    // written directly: if `next` equals the previous value, the typed text
    // would otherwise stay in the box
    input.set_value(&next.to_string());
    on_commit.run(next);
};
```

This is the one place where the handler writes to the DOM directly, and the comment
explains why. If the user types `"abc"` and the value falls back to the old `16`,
the signal doesn't change (16 → 16). So nothing re-runs, and `"abc"` would stay on
screen. Signals only push *changes*. Remember this edge case.

## Talking back to the parent: `Callback`

`NumberInput` doesn't own the value. It reports it:

```rust
pub fn NumberInput(value: Signal<u32>, on_commit: Callback<u32>, ...)
```

This is the frontend's version of dependency inversion. The child gets a read-only
view of the data plus a function to call, and the parent decides what "commit"
means. `SizeInput` (`size_input.rs:40`) wraps two `NumberInput`s and turns each
commit into a whole new `Size`:

```rust
let on_width = Callback::new(move |width| on_commit.run(Size { width, ..size.get_untracked() }));
```

`Callback<T>` is `Copy` (it's arena-backed, like signals), so it can be passed into
many closures without cloning.

## When you need the element itself: `NodeRef`

Some things aren't state: playing a video, focusing an input, measuring a size.
For those you need the element:

```rust
// src/pages/outputs.rs:189
let video = NodeRef::<leptos::html::Video>::new();
...
view! { <video node_ref=video src=file.url controls=true loop=true></video> }
...
if let Some(video) = video.get_untracked() { let _ = video.play(); }
```

## Global listeners

`window_event_listener(ev::keydown, ...)` (`outputs.rs:193`) listens on the whole
window, which is how the page gets ← → Space R shortcuts. It is removed
automatically when the component unmounts (chapter 07). Note `typing(&ev)`: the
shortcuts are skipped when the focus is in an input. That's a detail that's easy
to forget.

## Exercises

1. Make the "new storyline name" box in `Templates` uncontrolled (drop `prop:value`).
   What breaks after you create a storyline? (Look at `on_new`.)
2. In `NumberInput`, delete the `input.set_value(...)` line, type `abc` and press
   Enter. Then explain the bug using the word "change".
3. Add an Escape shortcut to `outputs.rs` that jumps to the first file.

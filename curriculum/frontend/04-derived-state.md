# 04 — Derived state: closures, `Signal::derive`, `Memo`

Most of what's on screen isn't stored. It's *computed* from stored state. On the
backend you'd compute it in the response mapper. Here you have three tools, from
cheapest to most deliberate.

## 1. A plain closure (the default)

```rust
// src/pages/outputs.rs:178
let count     = move || files.with(Vec::len);
let has_files = move || count() > 0;
let at_last   = move || index.get() + 1 >= count();
let current   = move || files.with(|f| f.get(index.get()).cloned());
```

A closure that reads signals is itself reactive, because whoever calls it
(a `view!` hole, an attribute) ends up reading the signals. Closures compose.
`at_last` calls `count`, and the dependency on `files` comes along with the call.

Cost: it re-computes **every time it's called**, and anything that depends on it
re-runs whenever *any* of its inputs change, even if the result is the same.

One small detail at `outputs.rs:180`: the comment says `at_last` lives outside the
`view!` because a `>` inside an attribute in the macro would close the tag. Pulling
derived values out into named closures is also just more readable.

## 2. `Signal<T>`: a type-erased "something readable"

```rust
// src/components/size_input.rs:37
pub fn SizeInput(size: Signal<Size>, on_commit: Callback<Size>) -> impl IntoView {
    let width  = Signal::derive(move || size.get().width);
    let height = Signal::derive(move || size.get().height);
    ...
    <NumberInput value=width ... />
```

`NumberInput` takes `value: Signal<u32>`. It doesn't care whether that's a real
`RwSignal`, a `ReadSignal`, or something derived from a bigger struct.
`Signal::derive` wraps a closure so that it can be passed as a prop. Use `Signal<T>`
as the prop type when a component only needs to *read* a value. It's the reactive
equivalent of taking `&T` instead of `Vec<T>`.

## 3. `Memo`: cached, and it stops propagation

```rust
// src/pages/templates.rs:846
let unsaved  = Memo::new(move |_| doc.with(Doc::is_unsaved));
let saving   = Memo::new(move |_| doc.with(|d| d.saving));
let deleting = Memo::new(move |_| doc.with(|d| d.deleting));
```

Here is why these are `Memo`s and not closures. `doc` is one big `RwSignal<Doc>`
(chapter 09). **Every** keystroke in any scene does `doc.update(...)`. With plain
closures, the Save button's `disabled`, its label and the "unsaved changes" tag
would all re-run on every keystroke.

A `Memo` re-computes when `doc` changes, but it only **notifies its own readers
when the result is different** (`PartialEq`). Typing in a scene recomputes
`saving` (still `false`) and stops there.

So the rule of thumb is:

- **closure**: cheap computation, few readers. This is the default.
- **`Memo`**: expensive computation, or (more often in this crate) narrowing a big
  signal down to the small slice a widget cares about.

The best example in the crate is `live_preview.rs:186`:

```rust
// changes only when another file is to be shown, so that fetching the list
// again doesn't restart a playing video
let shown = Memo::new(move |_| (current().map(|f| f.path.0), arrivals.get()));
```

Without the memo, re-fetching the file list would rebuild the `<video>` element
and restart playback, even when the same file is still on show. That's a bug that
only shows up when you watch the screen, and it's the kind of thing `Memo` exists
to prevent.

## Exercises

1. In `outputs.rs`, `current` clones an `UploadedFile` on every call, and it's
   called three times in the caption. Would a `Memo` help? What would it cost?
   (Hint: `UploadedFile` would need `PartialEq`.)
2. In `StorylineView`, change `saving` to a plain closure. Use
   `leptos::logging::log!` inside it to count how often it runs while you type.
   Change it back and count again.
3. `SceneRow` (`templates.rs:547`) mixes `Memo`s and closures. For each one,
   decide whether you agree with the choice.

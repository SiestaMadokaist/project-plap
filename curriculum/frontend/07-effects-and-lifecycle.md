# 07 — Effects & lifecycle: talking to the world outside the reactive graph

## Effect = "when these signals change, do a side effect"

Views are reactions that produce DOM. **Effects** are reactions that produce
anything else: the tab title, `localStorage`, a log, a network call.

```rust
// src/components/page_title.rs
pub fn use_page_title(title: impl Fn() -> String + 'static) {
    Effect::new(move |_| document().set_title(&title()));
}
```

The effect runs once, records which signals `title()` read, and runs again whenever
any of them change. `Templates` passes a title that reads `library.current()`, so
opening another storyline renames the tab, and no code anywhere says "now update
the title".

The `use_*` name is borrowed from React hooks: a function that sets up reactive
machinery for the calling component. It's a convention, not a language feature.

### Effects with memory

The closure receives **the value it returned last time**:

```rust
// src/pages/outputs.rs:168 — "whatever was announced while disconnected was missed"
Effect::new(move |opened: Option<bool>| {
    let open   = connection.is_some_and(|c| c.status.get() == Status::Open);
    let before = opened.unwrap_or(false);     // None on the first run
    if open && before { load_dates(true); }   // a *re*connect: refetch
    before || open                            // remembered for next run
});
```

That's a small state machine with no extra signal: "have we ever been open?" It
reacts to *re*connects (missed messages) but not to the first connect (the initial
fetch already covers that).

### When *not* to use an effect

If you're computing a value from signals, use a closure or `Memo` (chapter 04),
**not** an effect that writes another signal. "Effect writes signal B when A
changes" is the frontend's "denormalised column kept in sync by a trigger": it
works, but it's a source of bugs. The crate mostly avoids it. The exception,
`live_preview.rs:152` (re-polling while a file is still missing), is a real side
effect (a network retry), so it's justified.

## Lifecycle: owners and cleanup

Every component has a reactive **owner**. Signals, memos, effects and resources
created while the component is being built belong to it. When the component is
removed from the page (you navigate away, or a `match` arm switches), the owner is
**disposed**: its effects stop, its signals die, and its `on_cleanup` callbacks run.

That gives you RAII for the UI. Look at `debounce.rs`:

```rust
pub fn debounced(delay: Duration, action: impl Fn() + Copy + 'static) -> impl Fn() + Copy {
    let pending = StoredValue::new(None::<TimeoutHandle>);
    let cancel = move || { if let Some(h) = pending.try_update_value(Option::take).flatten() { h.clear(); } };
    on_cleanup(cancel);                     // component gone → cancel the pending timer
    move || {
        cancel();                           // a new call restarts the countdown
        pending.set_value(set_timeout_with_handle(action, delay).ok());
    }
}
```

Without `on_cleanup`, a timer could fire 300 ms after the page was left and write
into dead signals. `notifications::listen` does the same thing for the websocket
(`on_cleanup` aborts the connection loop), and `window_event_listener` does it
internally for the keydown handler.

**Rule: whatever a component starts (timer, socket, listener), it must stop in
`on_cleanup`.** The `debounced` and `listen` helpers bake that in, so callers can't
forget it. That's good design.

### Why `debounced` matters here

`SceneRow` re-evaluates a template on every keystroke, but only through
`debounced(EDIT_DEBOUNCE, ...)` (`templates.rs`, `on_content_settled`). `Outputs`
refetches on websocket messages through `debounced(UPLOAD_DELAY, ...)`, so ten files
announced at once cost one fetch.

## Owners outside of rendering (advanced)

`spawn_local` code runs *later*, outside any component build, so there is no
"current owner" at that point. A signal created there belongs to nobody and is never
cleaned up. `Library` solves this by capturing the page's owner at construction
time:

```rust
// src/pages/templates/library.rs:35, 230
owner: StoredValue::new(Owner::current()),
...
fn insert(self, id: StorylineId, storyline: Storyline, saved: Option<Value>) {
    let create = || RwSignal::new(Doc::new(storyline, saved));
    let doc = self.owner.with_value(|owner| match owner {
        Some(owner) => owner.with(create),    // create the signal *as if* during render
        None => create(),
    });
    self.opened.update(|o| o.push((id, doc)));
}
```

A storyline fetched asynchronously becomes an `RwSignal<Doc>` owned by the page, and
is cleaned up with it. You'll rarely need this, but when "signal created in async
code" turns up, this is the fix.

## Exercises

1. Write `use_local_storage(key, signal)`: an effect that saves a signal to
   `LocalStorage` on every change. Where in the crate is this done by hand today?
   (Hint: `live_preview.rs`, `autoplay`.)
2. Remove the `on_cleanup` from `debounced`. Type in a scene, then navigate away
   within 300 ms. What happens? (Check the console.)
3. Explain in your own words why `use_page_title` doesn't need an `on_cleanup`.

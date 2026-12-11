# 06 — Async: `spawn_local`, `LocalResource`, `Suspense`

The browser runs on one thread with an event loop. You can't block it (no
`block_on`, no `std::thread::sleep`): the page would freeze. So every network call is
a future that you **hand to the event loop** and react to when it finishes.

The crate does this in two styles. Knowing when to use which is the whole skill.

## Style A: imperative, with `spawn_local` + signals

Use this when the async work is **triggered by an action** (a click, a message).

```rust
// src/pages/login.rs:94 (trimmed)
let start = move |_| {
    if pending.get_untracked() { return; }       // guard against double-click
    pending.set(true);
    error.set(None);
    spawn_local(async move {                     // fire and forget onto the event loop
        match authenticate(step).await {
            Ok(jwt)     => { session::save(&jwt); set_session.set(Some(jwt)); }
            Err(message)=> { error.set(Some(message)); step.set(Step::Idle); }
        }
        pending.set(false);
    });
};
```

The pattern is always the same:

1. set "in progress" state (`pending`, `loading`, `saving`) **before** spawning,
2. `spawn_local` the future,
3. write the result *or* the error into signals,
4. clear "in progress".

The view never awaits anything. It just shows whatever the signals say, and that
includes the in-between states ("Working…", the disabled button). Note how
`authenticate` takes `step: RwSignal<Step>` and moves it forward as it goes
(`Connecting → Requesting → Signing → Verifying`). Async code can write to the UI
while it runs, which is how you get progress narration for free.

`spawn_local` (not `spawn`) is used because wasm futures are `!Send`: there's only
one thread, and JS values can't cross threads anyway.

## Style B: declarative, with `LocalResource` + `<Suspense>`

Use this when the async work is **data that the view needs**, a function of some
inputs.

```rust
// src/pages/controls.rs:756 (ComputePanel)
let items = LocalResource::new({
    let api = api.clone();
    move || {
        let api = api.clone();
        let region = region.get();      // tracked → refetch when region changes
        reload.track();                 // tracked → refetch when reload is bumped
        async move { api.list_compute(region).await }
    }
});
```

A resource is "a `Memo`, but async". Its closure is reactive. When `region`
changes, it re-runs and fetches again by itself, with no handler involved.

`reload.track()` is a common trick. `reload` is a `u32` signal whose value is never
used. Bumping it (`set_reload.update(|n| *n += 1)`) simply means "refetch". In
`Controls` (`controls.rs:983`), one counter is shared across panels, so queuing a
model download in one panel refreshes the queue panel next to it.

Reading it is done with `<Suspense>` + `Suspend`:

```rust
// src/pages/controls.rs:200
<Suspense fallback=|| view! { <p class="muted">"Loading…"</p> }>
    {move || Suspend::new(async move {
        match items.await {
            Ok(resp) => /* rows */,
            Err(e)   => /* error */,
        }
    })}
</Suspense>
```

`Suspense` shows the fallback while any resource read inside it is pending.

## Choosing

|                         | `spawn_local` + signals            | `LocalResource` + `Suspense`        |
|-------------------------|------------------------------------|-------------------------------------|
| triggered by            | an action                          | inputs changing                     |
| loading/error state     | you write it by hand               | built in                            |
| writes (POST, delete)   | ✅                                 | ❌ (a resource is a read)           |
| control over the result | full (merge, keep position, ...)   | replace-only                        |

The `Outputs` page (`outputs.rs`) fetches data, yet it uses **Style A**. Why? It
needs fine control: keep the same file on show after a refresh (`landing()`), follow
the newest file onto a new day, and handle replies that come back out of order.
A resource only replaces its value.

## The race condition you must handle

The user picks day A, then day B. The request for A is slow and comes back
**after** B. Without protection, A's files overwrite B's. Your backend never had
this problem, because a request handler can't be "superseded" by the next request.

`outputs.rs:67` solves it with a request counter:

```rust
let latest = StoredValue::new(0u32);
let next_request = move || { let id = latest.get_value().wrapping_add(1); latest.set_value(id); id };
let is_latest    = move |id: u32| latest.try_get_value() == Some(id);

// in load_files:
let id = next_request();
spawn_local(async move {
    let reply = api.get_value().list(date).await;
    if !is_latest(id) { return; }      // a newer request exists: drop this reply
    ...
});
```

`StoredValue` is used here, not a signal, because no view needs to re-render when
the counter changes. `live_preview.rs` has the same pattern (`latest`, `live_preview.rs:105`).
(`LocalResource` handles this race for you: that's a point in its favour.)

## Unmounted while waiting

The user navigates away while a request is in flight, so the component and its
signals are gone. When the reply arrives, `files.set(...)` would panic. That's why
the code after an `.await` uses **`try_set` / `try_update`**, which become no-ops on
a disposed signal (`outputs.rs:94-102`, and everywhere in `library.rs`).

Rule: **after an `.await`, every signal write is a `try_` write.**

## Exercises

1. In `ModelList`, the Refresh button bumps `reload`. Find every reader of that
   signal. Could a `LocalResource` method replace the counter? (Look at
   `LocalResource::refetch` in the Leptos 0.7 docs.) Which do you prefer, and why?
2. Remove the `is_latest` check in `load_files`, throttle the network in devtools
   to "Slow 3G", and switch days quickly. Reproduce the bug.
3. Rewrite the day dropdown of `Outputs` with a `LocalResource` keyed on
   `selected`. Which features of the current page are hard to keep?

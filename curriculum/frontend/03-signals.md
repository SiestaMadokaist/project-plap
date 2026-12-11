# 03 — Signals: state that lives inside the program

## The problem they solve

Your backend has no mutable state in the program. In the frontend, state *must* live
in the program, and when it changes, the parts of the screen that show it have to
update. Signals are how that happens.

A **signal** is a mutable cell that **remembers who read it**. When you write to it,
it re-runs everything that read it.

```rust
// src/app.rs:18
let (auth, set_auth) = signal(session::load());   // ReadSignal<Option<JWT>>, WriteSignal<..>

view! {
    {move || match auth.get() {          // this closure READ `auth` → it is subscribed
        Some(jwt) => view! { <Routed .../> }.into_any(),
        None      => view! { <Login set_session=set_auth /> }.into_any(),
    }}
}
```

When `Login` calls `set_session.set(Some(jwt))` (`login.rs:105`), the closure
re-runs, `match` takes the other arm, and the login screen is replaced with the app.
Nothing calls "re-render". **The write to the signal is the re-render.**

That's what the app does on login: one signal at the root decides which shell is
shown. Logging out (`account.rs:17-20`) writes `None` to the same signal and swaps
back.

## Two flavours

```rust
let (read, write) = signal(0);   // split: hand out read-only or write-only
let both = RwSignal::new(0);     // one handle that does both
```

The crate uses both:

- **Split** when a child should only be able to do one thing.
  `Login(set_session: WriteSignal<Option<JWT>>)` can log you in but can't read who
  is logged in. That's the principle of least privilege, applied to props.
- **`RwSignal`** for local state that the component both reads and writes
  (`login.rs:90-92`: `step`, `pending`, `error`).

## The API (you'll use all of these)

| Call                       | Subscribes? | What it does                                        |
|----------------------------|-------------|-----------------------------------------------------|
| `s.get()`                  | yes         | clone the value out                                  |
| `s.with(\|v\| ...)`        | yes         | borrow the value, no clone (use it for `Vec`s, big structs) |
| `s.get_untracked()`        | **no**      | read without subscribing                             |
| `s.with_untracked(...)`    | **no**      | borrow without subscribing                           |
| `s.set(v)`                 | —           | replace, then notify                                 |
| `s.update(\|v\| ...)`      | —           | mutate in place, then notify                         |
| `s.try_*`                  | —           | same, but returns `None` if the signal was disposed  |

**Tracked vs untracked is the second-most-important rule** (after "components run
once"). Inside a reactive closure, a `.get()` creates a dependency. In an event
handler you're reading *now* and don't want a dependency, so you use `_untracked`:

```rust
// src/pages/login.rs:94 — a click handler, not a reactive context
let start = move |_| {
    if pending.get_untracked() { return; }   // "is it pending right now?"
    pending.set(true);
    ...
};
```

(In an event handler, a tracked `.get()` would usually do no harm, since there's no
reactive owner to subscribe. But writing `_untracked` states your intent, and the
crate does it consistently. That's good practice.)

## Why signals are `Copy` (and why `move` closures don't hurt)

Look at `login.rs`. `step`, `pending` and `error` are moved into the `start` closure,
into the `async move` block, *and* into several `view!` closures. In ordinary Rust
that would be "use of moved value".

It works because a Leptos signal isn't the data. It's a small **ID (handle) into an
arena** that the reactive runtime owns. The ID is `Copy`, so every `move` closure
gets its own copy of the handle, and all the copies point at the same cell.

Compare this with the backend: it's like passing a primary key around instead of
the row. The "DB" here is the reactive arena.

The same trick gives you **`StoredValue<T>`**: an arena slot that is `Copy` but
*not* reactive, for things you need to share across closures without triggering
re-renders (`outputs.rs:59`, `StoredValue::new(UploadApi::new(...))`, and the
`latest` counter at `outputs.rs:67`).

## Who owns the arena slot? (preview of chapter 07)

A signal created inside a component belongs to that component. When the component
is unmounted, its signals are **disposed**. After that, `.set()` would panic, and
`.try_set()` returns `None`. That's why async code that may finish after the user
navigated away uses `try_set` / `try_update` (`outputs.rs:94-102`). It'll come up
again.

## Exercises

1. In `Login`, change `pending` from `RwSignal` to a `signal()` pair. Which parts
   need the reader and which need the writer?
2. Add a click counter to `DashBar`: a button showing `"clicked N times"`. Use
   `update(|n| *n += 1)`.
3. Break it on purpose: read the counter with `get_untracked()` inside the
   `view!` closure and observe that the text no longer updates. Explain why in one
   sentence.

# 08 — Lists & keys

## `<For>`

```rust
// src/pages/outputs.rs:264
<For
    each=move || dates.get()            // reactive: the list
    key=|date| *date                    // identity of each item
    children=move |date| view! { <option value=date.to_string()>{date.to_string()}</option> }
/>
```

When `each` changes, `<For>` diffs the old keys against the new ones:

- key still present → the **existing row is kept** (its DOM, its signals, its
  effects),
- key gone → that row is unmounted (cleanup runs),
- new key → `children` is called to create a row.

Compare with the alternative, `{move || dates.get().into_iter().map(|d| view!{...}).collect_view()}`.
That rebuilds every row on every change: simpler, but it throws away the rows'
state and DOM.

## Keys are identity, so choose them carefully

A key answers the question "is this the same row as before?" A wrong key gives
bugs that look like ghosts: the text you typed shows up in the wrong row, or a
video keeps playing in a row that now shows a different file.

This is why `Doc` has a `keys` vector (`templates.rs:134`):

```rust
/// A storyline plus a stable key for each scene. `Draft` has no id, and
/// positions change when scenes are deleted or reordered.
struct Doc {
    storyline: Storyline,
    /// `keys[i]` identifies `storyline.scenes[i]`
    keys: Vec<usize>,
    next_key: usize,
    ...
}
```

A scene (`Draft`) is a domain type with no id. You could key by position, but
deleting scene 2 would make the old scene 3 "become" scene 2. `SceneRow` for key 2
would stay mounted, with the *previous* scene's local state (its `rows`, its
debounce timer, its image preview). So the frontend invents a **UI-only identity**:
an increasing counter that is never reused, kept in step with `scenes` by every
method that changes it (`push`, `insert_after`, `remove`, `move_to`).

Note the design choice: the domain type stays pure (no UI ids leak into `Storyline`
or the DTO), and the UI keeps its identity concerns to itself. That's the same
separation the AGENTS.md DTO rule is about, applied in the other direction.

## `<For>` as a "remount when X changes" switch

The last `<For>` in `Templates` iterates over an `Option` (0 or 1 items):

```rust
// src/pages/templates.rs (end of Templates)
// keyed so switching storylines remounts the view. A plain closure
// would reuse rows whose keys match, leaving stale state behind.
<For
    each=move || library.current()          // Option<(StorylineId, RwSignal<Doc>)>
    key=|(id, _)| id.clone()
    children=move |(_, doc)| view! { <StorylineView doc ... /> }
/>
```

This is a trick: "when the storyline id changes, throw away the whole
`StorylineView` and build a new one". Both storylines have scene keys `0, 1, 2…`, so
without it the inner `<For>` would see "same keys" and keep the old rows. The
comment explains the trick, which is the minimum a trick like this needs.

## Rows that read from the parent's state

`SceneRow` receives only `doc: RwSignal<Doc>` and its `scene: usize` key. It reads
its data *through* the key on every access:

```rust
let content = move || doc.with(|d| d.scene(scene).map(|draft| draft.raw.content.0.clone()).unwrap_or_default());
let number  = move || doc.with(|d| d.position(scene).map(|i| i + 1));
```

The row stays correct when scenes above it are inserted or removed: `number` updates,
and the row itself isn't rebuilt. `d.scene(scene)` returns `None` once the scene is
deleted, so a row that is being unmounted (or an async task that finishes late)
can't write to the wrong scene.

## Exercises

1. Change the scene `<For>`'s key to the scene's *position*. Add three scenes, type
   different text in each, delete the first one, and describe what you see.
2. Replace the "remount" `<For>` with a plain `{move || library.current().map(...)}`
   and switch between two storylines with the same number of scenes. Find the
   stale state.
3. Why is `next_key` never decremented, not even after `remove`?

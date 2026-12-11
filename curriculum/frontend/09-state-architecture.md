# 09 — State architecture: where your backend instincts come back

Chapters 03–08 taught the primitives. This chapter is about **where to put state
and logic** when a page gets big. The storyboard page (`pages/templates.rs` +
`pages/templates/*`) is the best-designed part of the crate, and it maps closely
onto what you already do on the backend.

## The shape: one signal holding a domain-ish struct

```rust
// src/pages/templates.rs:134
struct Doc {
    storyline: Storyline,                     // the real domain data (what gets saved)
    keys: Vec<usize>, next_key: usize,        // UI identity (chapter 08)
    errors: HashMap<usize, String>,           // per-scene evaluation errors
    saved: Option<Value>,                     // server snapshot → "unsaved changes"
    saving: bool, deleting: bool,             // in-flight flags
    sync_error: Option<String>,
    refining: HashSet<usize>,                 // scenes waiting on the LLM refiner
    refine_progress: Option<(usize, usize)>,
    images: HashMap<usize, ImageState>,       // upload state per scene
    generations: HashMap<usize, Generation>,  // queue state per scene
}

// owned by the page as:
RwSignal<Doc>
```

There are two broad schools for frontend state:

1. **Many small signals**, one per field. Every change is precise, but logic ends
   up spread across closures, and invariants ("`keys` and `scenes` have the same
   length") are hard to keep.
2. **One signal around a struct** with methods. Invariants live in one place, and
   the logic is plain Rust. The cost is that every update notifies every reader,
   which `Memo` then narrows (chapter 04).

`Doc` is school 2, and `Outputs` / `LivePreview` are school 1. Both are legitimate.
The rule of thumb: **use school 2 once fields have invariants between them.**

## The key idea: logic is plain methods, and signals only wrap them

Look at what the `Doc` methods *don't* contain: no signals, no `view!`, no
`spawn_local`. They are ordinary `&mut self` Rust:

```rust
impl Doc {
    fn push(&mut self, draft: Draft) { ... }
    fn remove(&mut self, key: usize) { ... }          // keeps scenes/keys/errors/images in step
    fn evaluate(&mut self, key: usize) { ... }
    fn move_to(&mut self, key: usize, target: usize) { ... }
    fn start_refine(&mut self, key: usize) -> Option<(Compiled, Medium)> { ... }
    fn finish_refine(&mut self, key: usize, original: &Compiled, reply: Result<Compiled, DomainError>) { ... }
}
```

The reactive layer is then a one-line adapter:

```rust
let on_add   = move |_| doc.update(|d| d.push(blank_draft(tipe)));
let evaluate = move || doc.update(|d| d.evaluate(scene));
```

This is your backend architecture, moved into the browser:

| Backend                                  | Storyboard page                         |
|------------------------------------------|-----------------------------------------|
| domain logic, pure, testable             | `impl Doc` methods                      |
| DB transaction                           | `doc.update(\|d\| ...)`                 |
| route handler: parse, call, respond      | `on:click` closure: one `doc.update`    |
| response serializer                      | `view!` + `Memo`s reading `doc`         |

**So the place where the frontend's mutation happens is contained.** It's still
"mutation outside the logic". It's just that the "outside" is
`doc.update(...)` instead of `dynamo.put_item(...)`.

## Async without data races: the start / await / finish pattern

Here's the hard part. A refinement takes seconds (an LLM call). While it runs, the
user can edit the prompt, delete the scene, or leave the page. How do you write the
result back safely?

```rust
// src/pages/templates.rs:333
async fn refine_scene(doc: RwSignal<Doc>, api: WorkerApi, key: usize) {
    // 1. START — synchronous, validates and marks "in flight", returns what to send
    let Some((original, medium)) = doc.try_update(|d| d.start_refine(key)).flatten() else {
        return;  // nothing to send, already refining, or the page is gone
    };
    // 2. AWAIT — no borrow of `doc` is held across this
    let reply = api.refine(original.clone(), medium).await.map(|r| r.prompt);
    // 3. FINISH — synchronous, re-validates against the *current* state
    doc.try_update(|d| d.finish_refine(key, &original, reply));
}
```

And `finish_refine` doesn't trust that the world stood still:

```rust
let current = self.scene_mut(key)                         // scene deleted? → None
    .and_then(|draft| draft.evaluated.as_mut())
    .filter(|e| e.original == *original);                 // prompt edited? → drop the reply
```

This is **optimistic concurrency**, the same idea as a conditional write in DynamoDB
(`ConditionExpression: version = :expected`). The "version" here is the prompt text
the request was made with. `generate_scene` (`templates/generate.rs:67`) and
`Library::save` (`library.rs:157`, where the snapshot is taken *before* the await, so
edits made during the save stay "unsaved") follow the same pattern.

Here's why it is designed this way:

- `start_` and `finish_` are **synchronous `&mut self` methods**. They are unit-testable
  without a browser, without async, without signals.
- No signal borrow is held across an `.await`. (Holding a `.with()` borrow across an
  await isn't possible anyway, and this structure makes it impossible by
  construction.)
- `try_update` turns "the page is gone" into a quiet `None`.
- The async function says it is "safe to outlive the page" in its doc comment, and
  the structure is what makes that true.

**When you write new async features, copy this pattern.**

## Splitting a big page: `impl Doc` across files

`pages/templates/generate.rs` and `image.rs` each add `impl Doc { ... }` blocks for
their own feature (generation state, image uploads). Rust allows several `impl`
blocks for one type across modules of the same crate, and `pub(super)` keeps them
private to the page. So the page is split **by feature, not by layer**: each file has
its state methods, its async function and its component together.

## A handle of signals: `Library`

```rust
// src/pages/templates/library.rs:17
#[derive(Clone, Copy)]
pub(super) struct Library {
    api: StoredValue<TemplateApi>,
    owner: StoredValue<Option<Owner>>,
    saved: RwSignal<Vec<StorylineId>>,
    opened: RwSignal<Vec<(StorylineId, RwSignal<Doc>)>>,   // signals inside signals
    pub selected: RwSignal<Option<StorylineId>>,
    pub error: RwSignal<Option<String>>,
}
```

Because every field is an arena handle, the struct is `Copy`. It's passed by value
into components and closures, and its methods take `self` (not `&self`) so they can
move into `spawn_local`. It works like a **repository/service object**: the page
calls `library.open(id)`, `library.save(doc)`, `library.delete(doc)`, and never
touches `TemplateApi` directly.

`opened` holds an `RwSignal<Doc>` *per storyline*. Switching storylines keeps
unsaved edits in memory, because each one has its own reactive cell, and the list
of them is itself reactive.

## Exercises

1. Write unit tests for `Doc::remove` and `Doc::move_to` (check that `keys` and
   `scenes` stay in step). Notice that you need no browser APIs, only a `Storyline`
   fixture.
2. Trace what happens when you click "refine", delete that scene, and the reply
   arrives afterwards. Name each line that makes it safe.
3. `Outputs` uses many small signals. Sketch an `OutputsState` struct with methods
   in school 2. Is it better? (There isn't a single right answer. Argue it.)
4. Find an async path in `controls.rs` that does *not* follow start/await/finish,
   and say whether it needs to.

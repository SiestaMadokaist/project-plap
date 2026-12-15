# 12 — Review: clean-code notes on `crates/frontend`

My opinions, after reading the whole crate for this curriculum. They are suggestions
for discussion, not changes I've made. Good parts first, because they're the
patterns worth making into rules.

## Worth keeping (and maybe writing into AGENTS.md)

1. **State logic as plain `&mut self` methods, with signals as a thin adapter**
   (`impl Doc`). This is the best idea in the crate. It's your backend's "pure
   core, effects at the edge", and it makes the hardest logic testable without a
   browser.
2. **The start / await / finish pattern with re-validation** (`refine_scene`,
   `generate_scene`, `Library::save`). It's optimistic concurrency done right.
   Candidate rule: *after an `.await`, signal writes are `try_` writes, and they
   re-check that the target still exists and is unchanged.*
3. **Helpers that own their cleanup** (`debounced`, `notifications::listen`). The
   caller can't forget to cancel.
4. **Pure decision functions pulled out of effects, with tests** (`next_wait`,
   `landing`, `snap`, `positive`).
5. **Comments that explain *why*, not what** (`number_input.rs:25`, the remount
   `<For>`, `at_last` and the `>` in macros). Keep doing this.
6. **UI-only identity (`Doc::keys`) kept out of the domain type.**

## Smells, roughly by how much they'd bother me

### 1. `send` is copy-pasted four times, and the copies have drifted
`plap.rs`, `template.rs`, `worker.rs` and `upload.rs` each have a private `send`.
Three return `Response<D>` and make every caller write `.await?.get()`. `upload.rs`
returns `D` directly. So "attach the token, decode the envelope" is a policy with four
copies, and the copies already disagree.

Suggestion: a single `AuthedClient { auth: JWT, host: URL }` with
`async fn post<P: Serialize, D: DTO>(&self, path, &P) -> Result<D, DomainError>`.
The per-feature clients then hold one and become one-liners per endpoint. That also
gives you one place to handle `NotAllowed` (next point).

### 2. Session expiry is handled in one page out of three
`controls.rs` matches `DomainError::NotAllowed` and logs you out, **three times**
(lines 349, 720, 942, identical bodies). `templates.rs` and `outputs.rs` never do. An
expired token there shows "Failed to ...: not allowed" and leaves you stuck. This is
a behaviour bug caused by the duplication. A `provide_context(SessionExpired(set_session))`
at the root plus one check in the shared client (point 1) would fix it everywhere.

### 3. Two styles for holding API clients
`Controls` passes `PlapApi` by value and does the `let api = api.clone();` dance in
every closure (`controls.rs`, ComputePanel/ModelList). `Templates`/`Outputs` wrap
clients in `StoredValue` (Copy) and call `api.get_value()`. The `StoredValue` style
is clearly less noisy. Pick it as the rule.

### 4. Prop drilling of `jwt` + `set_session`
Every page takes `jwt: JWT, set_session: WriteSignal<Option<JWT>>` only to pass them
to `DashBar` and to build API clients. This is the textbook case for **context**
(`provide_context` in `Routed`, `expect_context` where needed).

There's a counter-argument you may prefer: explicit props show every dependency in
the signature, the same way constructor injection does on the backend. Both are
defensible. What you shouldn't do is mix them by accident, so decide.

### 5. The `latest` request-counter is duplicated
`outputs.rs:67-74` and `live_preview.rs:105` re-implement "drop stale replies". A
tiny `struct Latest(StoredValue<u32>)` with `next()` / `is(id)` would name the
concept. (Or use `LocalResource` where the page's needs allow it, since it does this
for you.)

### 6. Stringly round-trip in `TemplateApi::list`
`TemplateApi::list` unwraps `StorylineId`s into `Vec<String>`
(`api/template.rs:33`), and `Library::refresh` immediately wraps them back into
`StorylineId` (`library.rs:78`). The API layer should return the domain newtype. You
already avoid this everywhere else.

### 7. Two very large files
`pages/controls.rs` (1024 lines) and `pages/templates.rs` (1037). Templates is
already half-split by feature (`templates/{library,generate,image,args}.rs`).
Continuing that (`templates/scene_row.rs`, `templates/doc.rs`) would be cheap.
Controls has one component per panel, and each one would make a natural file:
`controls/{model_list,compute,agent_commands,...}.rs`. The 150-line closures inside
`Suspense` in `ModelList` would read better as named components too.

### 8. The tests exist but nothing runs them
The frontend has 17 `#[test]`s, but CI only runs `cargo check` for the frontend,
and the Makefile says the crate doesn't build for the host. So these tests can rot
silently. Options: run them with `wasm-bindgen-test` in CI, or move the pure logic
(`Doc`, `landing`, `snap`, `next_wait`, ...) into a host-buildable module or crate
and test it there. The second option also *enforces* "worth keeping" #1:
logic that can't import `leptos` can't be reactive by accident.

### 9. Minor
- `login.rs:56` has a commented-out line of old code. Delete it, since git remembers it.
- `PlapApi.io_bucket` is `#[allow(dead_code)]`, "carried so callers don't have to
  thread it in later". That's YAGNI. Add it when something reads it.
- Errors become `String` at the UI boundary (`Result<JWT, String>` in login, `format!`
  in `sync_error`). That's fine for display. Just keep `DomainError` until the very
  last moment, because point 2 needs to `match` on it.

## Questions to answer for your "ideal clean code" doc

1. One big signal + methods (`Doc`) vs many small signals (`Outputs`): which is the
   default, and what is the threshold for switching?
2. Props vs context for cross-cutting things (session, API clients)?
3. Should every page-level async flow follow start/await/finish, even simple ones?
4. Should pure frontend logic be forced into a host-testable module?

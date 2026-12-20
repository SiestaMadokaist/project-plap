# Agent instructions — rust.lambda

## Introduction
The goal of this project, is not just for me to build a product, but also for me to find out what is my ideal programming clean code practice.
Often times, I'll ask for your feedback and suggestion especially during brainstorming, but please do not actively modify the source code unless I explicitly said so.
Then again, if my idea of clean code, smells like a bad practice, unjustified, or doesnt make sense, please point it out.

## Every `UsecaseAPI` payload/response must be a dedicated DTO

`UsecaseAPI<C>` (`crates/backend/src/application/ports/usecase.rs`) is the
contract between a usecase and the route handler that calls it
(`crates/backend/src/bin/api/routes/authorized.rs`). Both the request payload
a usecase takes and the `C` it returns **must** be a type defined in the `dto`
crate (`crates/dto/src/resources/...`) — never a bare `domain::` type, even
when the DTO would just be a one-field wrapper around it.

```rust
// dto/src/resources/computes.rs
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ComputeDTO(pub ComputeInstance); // wraps domain::commands::compute::ComputeInstance
impl DTO for ComputeDTO {}
```

is correct even though `ComputeDTO` adds nothing but a name. Implementing
`UsecaseAPI<ComputeInstance>` directly against the domain type is not
acceptable, no matter how tempting the shortcut looks for a "simple" endpoint.

Payload types follow the same rule and use `json_type!` (from `pkg::macros`)
to get `TryFrom<serde_json::Value>` for the `payload.try_into()?` call in the
route handler:

```rust
#[derive(Debug, Serialize, Deserialize)]
pub struct DeletePayload {
    pub action_id: ActionId, // domain::commands::command::ActionId
}
json_type!(DeletePayload);
```

Existing examples to follow: `dto::resources::commands::{DeletePayload,
GetListResponse, CpModelPayload, CpModelResponse}`, `dto::resources::models::
{GetListPayload, PreviewPayload, PreviewResponse}`, `dto::resources::computes::
{ComputeDTO, ComputeControlPayload, ComputeListPayload, ComputeListResponse}`.

### Why

`crates/frontend/src/api/plap.rs` (`PlapApi`) pins every call's expected
response type to a `dto::resources::*` type at the call site, e.g.:

```rust
self.send::<models::GetListResponse>(builder).await?.get()
```

If a usecase's `exec()` returned a `domain::` type directly and a later
refactor changed *which* domain type backs that endpoint (or changed the
domain type's own shape for an unrelated reason), every frontend call site
that hardcodes the old type would silently expect the wrong shape — nothing
would catch it at compile time, because the domain type isn't the contract,
it's an implementation detail of the usecase.

Routing every usecase through its own DTO means the wire contract for an
endpoint is a single, explicit type in `dto`, decoupled from whatever domain
type currently implements it. Endpoint X always returns `DtoX`; what `DtoX`
wraps internally can change freely without breaking `PlapApi`'s assumptions
about what endpoint X returns.


## Plan docs carry their progress

A plan is a file in `todos/feats/` (gitignored: nothing in `planning/` is tracked any more except
the `.ts` sketches). It starts with a `Status:` line, so a stale plan can't pass for a live one.
The stages, in order: **design** (brainstormed, maybe a skeleton) -> **backend** -> **frontend** ->
**done**. A plan with only one side (a backend-only change) skips the other.

```
Status: backend (2026-12-21): steps 1-3 built, step 4 next. Nothing in the frontend yet.
```

- **Only move it when the user says a feature is implemented.** "The backend is done" moves it to
  `frontend` (or `done`); do not infer it from the code and write it as fact. If you did read the code
  to answer a question, say so in the line ("read off the code, not confirmed by the owner").
- Move the **body** along with the status: the lists of `todo!`s, "not wired yet", and "what is
  additive" in the doc go stale first. Fix them in the same edit, and mention it.
- When it reaches **done**: set `Status: done (<date>)`, copy anything that is still open into
  `todos/feats/` (or `todos/bugfix/` if it is wrong today), and say the doc can be deleted. Delete it
  only when the user says so; git keeps the history. Fix the comments in the code that point at it.
- `todos/` is gitignored and holds what is left: `todos/feats/` for what is not built, and
  `todos/bugfix/` for what is wrong or risky today. Both hold plans and what is left of them.

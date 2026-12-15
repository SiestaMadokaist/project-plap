# Frontend curriculum — `crates/frontend`

A path through the Leptos frontend, from "what even runs in the browser" to the
state-architecture patterns the storyboard page uses. Every chapter points at real
code in this repo; read the chapter, then read the file it cites.

## The one idea to carry from the backend

On the backend, a request comes in, you compute a response, and the process forgets
everything. State lives **outside** the program (DynamoDB, S3). Your code is
"immutable JS in a different syntax" because nothing in it has to survive between
requests.

The frontend is the opposite: **the program stays alive for as long as the tab is open,
and it is the database.** The user clicks, data arrives over the network, a websocket
pushes a message, and every one of those events changes state that lives *inside*
the program. Then the screen has to show the new state.

So the frontend needs an answer to one question your backend never asked:

> When a piece of in-memory state changes, how does exactly the right part of the
> screen update?

Leptos's answer is **signals** (fine-grained reactivity). Nearly everything in this
curriculum is a consequence of that answer.

A rough translation table to keep in your head:

| Backend (this repo)                         | Frontend (this repo)                                       |
|---------------------------------------------|------------------------------------------------------------|
| DynamoDB / S3 row                           | a signal (`RwSignal<T>`)                                   |
| route handler (`routes/authorized.rs`)      | an event handler (`on:click=move \|_\| ...`)               |
| usecase / domain logic                      | plain methods on a state struct (`Doc::evaluate`, ...)      |
| `UsecaseAPI::exec` returns a DTO            | the `view!` reads state and returns DOM                    |
| request lifetime                            | component lifetime (mounted → unmounted)                   |
| background worker / queue                   | `spawn_local(async { ... })`                               |
| HTTP client to another service              | `api/*.rs` (`PlapApi`, `TemplateApi`, ...)                 |

## Chapters

| #  | Chapter                                                  | Level        | Main files                                           |
|----|----------------------------------------------------------|--------------|------------------------------------------------------|
| 01 | [Build & boot](01-build-and-boot.md)                     | basics       | `index.html`, `build.rs`, `env.rs`, `main.rs`        |
| 02 | [Components & `view!`](02-components-and-view.md)        | basics       | `components/dash_bar.rs`, `account.rs`, `app.rs`     |
| 03 | [Signals](03-signals.md)                                 | core         | `app.rs`, `pages/login.rs`                           |
| 04 | [Derived state](04-derived-state.md)                     | core         | `size_input.rs`, `outputs.rs`, `templates.rs`        |
| 05 | [Events & the DOM](05-events-and-the-dom.md)             | core         | `number_input.rs`, `outputs.rs`                      |
| 06 | [Async & resources](06-async-and-resources.md)           | intermediate | `login.rs`, `controls.rs`, `outputs.rs`              |
| 07 | [Effects & lifecycle](07-effects-and-lifecycle.md)       | intermediate | `page_title.rs`, `debounce.rs`, `outputs.rs`         |
| 08 | [Lists & keys](08-lists-and-keys.md)                     | intermediate | `outputs.rs`, `templates.rs`                         |
| 09 | [State architecture](09-state-architecture.md)           | advanced     | `pages/templates.rs`, `templates/library.rs`, `generate.rs` |
| 10 | [The API layer](10-api-layer.md)                         | advanced     | `api/*.rs`, `session.rs`                             |
| 11 | [JS interop & websockets](11-interop-and-websockets.md)  | advanced     | `wallet.rs`, `clipboard.rs`, `notifications.rs`      |
| 12 | [Review: clean-code notes](12-review.md)                 | discussion   | the whole crate                                      |

Chapters 01–05 are enough to read any component in the crate. 06–08 are enough to
*write* most of them. 09–11 explain why the big pages look the way they do. 12 is
where I give my opinion on the code.

## How to practice

Each chapter ends with exercises. Do them on a scratch branch
(`git switch -c scratch/frontend-learning`) and run:

```sh
make frontend-serve            # trunk serve, hot reload at http://127.0.0.1:8080
cargo check -p frontend --target wasm32-unknown-unknown   # fast type-check
```

The crate has `#[cfg(test)]` unit tests for its pure functions (`snap`, `landing`,
`next_wait`, ...). CI doesn't run them, and the Makefile notes that the crate is
wasm-only, so `cargo test -p frontend` on the host may not build. That gap comes up
again in chapter 12.

You don't need the real backend for most exercises. The login screen, and anything
that only uses local state, works without it.

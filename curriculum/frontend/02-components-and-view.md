# 02 — Components & `view!`

## A component is a function that runs once

```rust
// src/components/dash_bar.rs
#[component]
pub fn DashBar(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    view! {
        <header class="dash-bar">
            <span class="brand"> ... </span>
            <nav class="dash-nav">
                <a class="ghost-btn" href="/hq/controls">"Controls"</a>
                ...
            </nav>
            <Account jwt set_session />
        </header>
    }
}
```

- `#[component]` turns the function's parameters into **props**. The caller writes
  `<DashBar jwt=... set_session=... />`, and `<Account jwt set_session />` is the
  shorthand for `jwt=jwt set_session=set_session`.
- The name is PascalCase, and in `view!` PascalCase means "component" while lowercase
  means "HTML element".
- `view!` is JSX-like markup that compiles to Rust code which builds DOM nodes.
  Text has to be quoted (`"Controls"`) because it is a Rust string literal.

**The rule that matters most in Leptos:** the component function body runs **once**,
when the component is created. It does not re-run when something changes. (React is
the opposite, and re-runs the whole function on every render. If you've read React
code, forget that model here.)

So how does anything ever update? See the next section.

## Static vs reactive holes in the view

A `{...}` hole in `view!` holds either a **value**, which is rendered once, or a
**closure**, which Leptos re-runs when the state it reads changes:

```rust
// src/components/account.rs:9 — a plain value: computed once at creation
let user = session::claims(&jwt).map(|claims| view! { <span>{claims.username.to_string()}</span> });
view! { <div class="account">{user} ...</div> }

// src/pages/login.rs:142 — closures: re-run when `step` / `pending` change
<p class="auth-step" class:muted=move || !pending.get()>
    {move || step.get().label()}
</p>
```

The marker for "dynamic" is **the closure (`||`)**: a value is eager, a closure is
lazy. If you forget it, the value is read once and never updates. This is the most
common bug for newcomers:

```rust
{step.get().label()}          // ❌ an expression: evaluated now, renders the first label forever
{move || step.get().label()}  // ✅ a function: Leptos can call it again
```

`move` is *not* what makes it reactive. It's ordinary Rust ownership. The closure
is stored in the DOM tree and outlives the component function, so it has to own
what it captures (`'static`). Signals are `Copy`, so `move` just copies their
handles in. You'll write `move ||` almost every time, but `||` is the part that
matters.

### How Leptos knows *when* to call it again

The renderer wraps each closure in a small reaction and sets it as the "current
observer" before calling it. A tracked read such as `step.get()` notices the current
observer and adds it to `step`'s subscriber list. Later, `step.set(..)` walks that
list and re-runs those closures. Each one patches only its own DOM node, and the
component function never runs again.

```rust
// roughly what get/set do
fn get(&self) -> T { if let Some(o) = CURRENT_OBSERVER { self.subscribers.insert(o) } self.value.clone() }
fn set(&self, v: T) { self.value = v; for s in &self.subscribers { s.rerun() } }
```

This is why the eager version gets stuck. `step.get()` runs during the component
body, where there's no reaction to subscribe, so nobody re-reads it.
`get_untracked()` is `get()` without the `subscribers.insert`. (Chapter 03 covers
signals in full.)

## Conditional rendering

The crate uses three idioms. They are equivalent in power, so the choice is
about readability:

```rust
// 1. Option<View> renders nothing when None   — src/pages/login.rs:146
{move || error.get().map(|message| view! { <div class="auth-error">{message}</div> })}

// 2. bool::then                                — src/pages/outputs.rs:292
{move || (!loading.get() && count() == 0).then(|| view! { <p>"No generated files"</p> })}

// 3. <Show>                                    — src/pages/outputs.rs:297
<Show when=has_files> ... </Show>
```

Use `<Show>` when the hidden block is large. It memoizes `when`, so the block is
only rebuilt when the condition actually flips. A plain closure, by contrast,
rebuilds its whole view every time *anything* it reads changes. In `outputs.rs`,
`has_files` reads the file count, and the block under it stays put while the count
moves from 3 to 4.

## `.into_any()`, or why `match` needs it

Every `view!` has its own concrete type, the way every closure does. A `match` arm
has to return one type, so branches that render different markup get type-erased:

```rust
// src/app.rs:21
{move || match auth.get() {
    Some(jwt) => view! { <Routed jwt=jwt set_session=set_auth /> }.into_any(),
    None      => view! { <Login set_session=set_auth /> }.into_any(),
}}
```

It's the same problem you'd solve with `Box<dyn Trait>` on the backend.

## Attributes worth recognising

| Syntax                         | Meaning                                                          |
|--------------------------------|------------------------------------------------------------------|
| `class="x"`                    | static HTML attribute                                            |
| `disabled=move \|\| ...`       | reactive attribute                                               |
| `class:muted=move \|\| bool`   | toggle a single class                                            |
| `prop:value=move \|\| ...`     | set the DOM **property**, not the attribute (see chapter 05)     |
| `on:click=handler`             | event listener (chapter 05)                                      |
| `data-state=...`               | any attribute, here used as a CSS hook (`connection_light.rs`)   |
| `node_ref=video`               | give me a handle to this element (chapter 05)                    |

## Routing

`app.rs` shows routing with `leptos_router`: a `<Router>` holding `<Route path=... view=... />`
entries. A route's `view` is a closure because the router calls it every time you
navigate to that page. That's why `jwt` is cloned *into* the closure and again
*inside* it (`app.rs:37-40`): the closure may be called many times, and each call
needs its own copy.

## Exercises

1. In `DashBar`, remove the `move ||` from a reactive hole somewhere (try
   `login.rs:143`) and watch the label get stuck. Put it back.
2. Write a `<Badge text: &'static str />` component and use it in `DashBar`.
3. Turn `outputs.rs:292`'s `bool::then` into a `<Show>` and decide which reads
   better.

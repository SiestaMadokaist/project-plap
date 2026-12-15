# 11 — JS interop & websockets: the edges of the wasm sandbox

## Three levels of reaching into the browser

**Level 1: a Leptos/gloo helper.** Use one when it exists.
`window()`, `document()`, `event_target_value`, `gloo_storage::LocalStorage`,
`gloo_net::http::Request`.

**Level 2: `web-sys`, the raw typed browser API.** Every browser method, typed,
behind Cargo features.

```rust
// src/clipboard.rs
pub async fn copy(text: &str) -> Result<(), String> {
    let window = window();
    if !window.is_secure_context() { return Err("the clipboard needs https or localhost".into()); }
    JsFuture::from(window.navigator().clipboard().write_text(text))   // JS Promise → Rust Future
        .await.map(|_| ()).map_err(|e| format!("{e:?}"))
}
```

`JsFuture::from(promise)` is the bridge between JS promises and Rust futures. Every
async browser API goes through it. `notifications::sleep` (`notifications.rs:37`)
builds a `Promise` around `setTimeout` by hand. Read it once, because it shows the
bridge clearly.

**Level 3: inline JavaScript via `#[wasm_bindgen]`**, when the JS ecosystem expects
JS-shaped code.

```rust
// src/wallet.rs:15
#[wasm_bindgen(inline_js = r#"
  let _providers = [];  ...
  export async function wallet_connect(preferred) { ... }
  export async function wallet_request(method, params) { ... }
"#)]
extern "C" {
    fn wallet_any_available() -> bool;
    #[wasm_bindgen(catch)]                // JS throw → Rust Err(JsValue)
    async fn wallet_connect(preferred: Option<String>) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn wallet_request(method: &str, params: JsValue) -> Result<JsValue, JsValue>;
}
```

Why JS here? EIP-6963 wallet discovery is event-listener choreography over untyped
objects. That's natural in JS and painful in web-sys. The design keeps the JS
**small and stateful** (it remembers which provider was picked), then wraps it in
typed Rust functions (`wallet::connect() -> Result<String, String>`). Everything
above `wallet.rs` sees only Rust types. `describe()` turns an arbitrary `JsValue`
error into a message with `js_sys::Reflect`, which is how you read a field of an
untyped JS object.

Rule: **keep `JsValue` inside the module that crossed the boundary.**

## The login flow, as a whole

`pages/login.rs::authenticate` is a useful flow to trace, because it crosses every
boundary in the app:

```
wallet::connect()            JS (inline)  → Rust String
Eth0x::eth(..)               pkg newtype validation
AuthApi::request_challenge   HTTP + DTO   → ServerChallenge
wallet::personal_sign(..)    JS (inline), a MetaMask popup
EthSign::try_from(..)        pkg newtype validation
AuthApi::login               HTTP + DTO   → JWT
session::save + set_session  localStorage + signal → the app swaps the shell
```

## Websockets: `notifications.rs`

This is the most advanced file in the crate. The server pushes `ServerMessage::NewFile`
when a file lands in the user's folder. `Outputs` and `LivePreview` use it to refresh
themselves.

The public API is small:

```rust
pub fn listen(url, jwt, on_message: impl Fn(ServerMessage)) -> Option<Connection>
pub struct Connection { pub status: ReadSignal<Status>, ... }   // + .reconnect()
```

Inside, there are four separate ideas.

### 1. Auth without headers
Browsers can't set headers on a websocket, so the JWT travels as a *subprotocol*
(`open_with_protocols(url, &[WS_PROTOCOL, &jwt.0])`). It's a known workaround, and
the backend has to accept it there.

### 2. A manual `poll_fn` instead of `while let Some(msg) = socket.next().await`
`session()` polls the socket by hand so it can notice the moment it leaves
"connecting" and set `Status::Open`. Nothing is ever sent, so `poll_ready` is
only used as an "is it open yet" signal. It's clever, and the comments explain it.
Before you copy this, ask whether a simpler loop plus a state check would do.

### 3. Reconnect with exponential backoff
```rust
fn next_wait(previous: i32, lasted_ms: f64) -> i32 {
    if lasted_ms >= STABLE_MS { RECONNECT_MS }                 // it was working: start over
    else { previous.saturating_mul(2).min(MAX_RECONNECT_MS) }  // failing: back off, cap at 5 min
}
```
It's a pure function with unit tests, extracted from the async loop. Same lesson as
chapter 09: pull the decision out of the side effect.

### 4. Cancellation tied to the component
```rust
let (connections, handle) = future::abortable(async move { loop { ... } });
replace(&running, Some(handle));          // abort the previous loop, if any
on_cleanup(move || replace(&running, None)); // component gone → abort
```
`reconnect()` and unmount both go through `replace`, so there is only ever one live
loop. `Rc<dyn Fn()>` + `StoredValue::new_local` keep the (non-`Send`) start closure
reachable from the `Copy` `Connection` handle.

### And the consumer side
`Outputs` doesn't refetch on every message. It refetches through `debounced(...)`
(chapter 07), plus an effect that refetches on *re*connect, because messages sent
while disconnected are lost. **A push channel is a hint. The REST call is the truth.**

## Exercises

1. Add `wallet::chain_id()` using `wallet_request("eth_chainId", ...)` without
   writing any new JS.
2. Write down the state machine of `listen` (Connecting → Open → Closed → wait →
   Connecting) and mark where each `set_status` happens.
3. Rewrite `session()` with a plain `while let Some(msg) = socket.next().await`.
   What do you lose? Is that loss worth the complexity of `poll_fn`?

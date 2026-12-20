# 01 — Build & boot: how Rust ends up in a browser tab

## The pipeline

```
crates/frontend/*.rs ──cargo (target wasm32-unknown-unknown)──▶ frontend.wasm
                                                                   │
                     wasm-bindgen generates JS glue ◀──────────────┘
                                                                   │
index.html + style.css ──trunk──▶ dist/index.html, dist/*.js, dist/*.wasm, dist/*.css
                                                                   │
                                     make frontend-deploy ──▶ S3 + CloudFront
```

- **WebAssembly (wasm)**: the browser can't run native machine code, but it *can* run
  wasm. `cargo` compiles the crate to `wasm32-unknown-unknown`.
- **wasm-bindgen**: wasm on its own can't touch the DOM. wasm-bindgen generates a small
  JS file that the wasm calls into (`document.createElement`, `fetch`, ...). The
  `web-sys` crate is the typed Rust API over those browser functions. That's why
  `Cargo.toml` lists web-sys *features* one by one (`HtmlInputElement`, `DragEvent`,
  ...): each feature switches on bindings for one browser type.
- **Trunk**: the bundler. It reads `index.html` and runs the build steps marked
  with `data-trunk`:

```html
<!-- crates/frontend/index.html -->
<link data-trunk rel="rust" href="Cargo.toml" />   <!-- build this crate to wasm -->
<link data-trunk rel="css"  href="style.css" />    <!-- copy + hash the stylesheet -->
<body></body>                                      <!-- empty: Rust fills it -->
```

The `<body>` is empty. There is no server-side rendering here (`leptos` is built
with `features = ["csr"]`, client-side rendering), so all of the HTML is created by
the wasm after it loads.

## Configuration is compiled in

There's no `std::env::var` at runtime in a browser, because a browser has no
environment variables. So config is baked in at **compile time**:

1. `build.rs` reads `.env.frontend` (or `.env.frontend.example`) and emits
   `cargo:rustc-env=PLAP_API_LOCAL=...`.
2. `src/env.rs` reads it with `option_env!` inside a `const`:

```rust
// src/env.rs:21
pub const ENV: Env = Env {
    api_local: match option_env!("PLAP_API_LOCAL") {
        Some(v) => v,
        None => "http://127.0.0.1:9001",
    },
    ...
};
```

Note that **everything in `ENV` ships to the user.** Anyone can read it in the
`.wasm`, so a secret must never go here. `build.rs` says so in its doc comment.

## Boot

```rust
// src/main.rs
fn main() {
    console_error_panic_hook::set_once();   // panics show up in the browser console
    leptos::mount::mount_to_body(App);      // run App(), attach its DOM to <body>
}
```

`main` returns right away, but the program doesn't exit. The wasm module stays
loaded, and from then on the code runs only in response to events: clicks, timers,
network replies, websocket messages. This is the first big difference from your
lambdas. **`main` is not the program. It is setup for an event loop that the
browser owns.**

`lib.rs` exists so that `main.rs` can stay tiny, and so the modules are reachable
from tests.

## Exercises

1. Run `make frontend-serve`, open the devtools Network tab, and find the `.wasm`
   download. How big is it? Run `make frontend-build` (release) and compare.
2. Search the built `dist/*.wasm` for your API base URL (`strings dist/*.wasm | grep http`).
   This shows that `ENV` is public.
3. Add `leptos::logging::log!("booted");` after `mount_to_body` and find the line in
   the browser console. (`log!` is your `println!` from now on.)

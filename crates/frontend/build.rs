/// Build-time config for the wasm bundle, read from the process env (`make` exports
/// `envs/.env.frontend`, gitignored, into it; `make frontend-build` also sets `PLAP_API_LOCAL`
/// from terraform's `api_url`). None of it is secret: it ends up in the shipped bundle.
/// Nothing is committed: the repo is public, so real hosts and buckets must not be in it.
///
/// A debug build falls back to the placeholders in `src/env.rs` for a missing key. A release
/// build (`trunk build --release`) **panics** on a missing key in [`REQUIRED`], the frontend's
/// version of the api's `SANITY_RUN`: a wrong deploy stops here and not in the browser.
const KEYS: &[&str] = &[
    "PLAP_API_LOCAL",
    "PLAP_API_REMOTE",
    "PLAP_MODEL_BUCKET",
    "PLAP_IO_BUCKET",
    "PLAP_WS",
    "PLAP_THUMB_BATCH",
];

/// Keys a release build can't go without. `PLAP_WS` is not here: empty means "don't listen".
const REQUIRED: &[&str] = &[
    "PLAP_API_LOCAL",
    "PLAP_API_REMOTE",
    "PLAP_MODEL_BUCKET",
    "PLAP_IO_BUCKET",
];

fn main() {
    let release = std::env::var("PROFILE").is_ok_and(|p| p == "release");
    let mut missing = Vec::new();
    for key in KEYS {
        println!("cargo:rerun-if-env-changed={key}");
        match std::env::var(key).ok().filter(|v| !v.trim().is_empty()) {
            Some(value) => println!("cargo:rustc-env={key}={value}"),
            None if release && REQUIRED.contains(key) => missing.push(*key),
            None => {}
        }
    }
    assert!(
        missing.is_empty(),
        "release build without {missing:?}: set them in envs/.env.frontend (see docs/frontend.md); \
         PLAP_API_LOCAL is set by `make frontend-build` from terraform's api_url"
    );
}

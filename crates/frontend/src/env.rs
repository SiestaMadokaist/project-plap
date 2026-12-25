//! Build-time configuration, baked into the wasm bundle.
//!
//! Values come from the build's process env (`make` exports `envs/.env.frontend` into it) and are
//! passed in by `build.rs` via `option_env!`. Nothing here is secret — it all ships to the
//! browser. A debug build (`trunk serve`, `cargo check`, CI) falls back to the placeholders
//! below when a key is unset; a **release build fails in `build.rs`** instead, so a shipped
//! bundle can't carry a placeholder.

/// The frontend's compiled-in config. Access through [`ENV`].
pub struct Env {
    /// Base URL of the API this frontend talks to by default: login, storylines,
    /// uploads and text to image. Default targets a local `cargo lambda watch`.
    pub api_local: &'static str,
    /// Base URL of the API in front of the GPU server: the controls page, and
    /// where i2v is queued unless the controls page says otherwise.
    pub api_remote: &'static str,
    /// S3 bucket holding the `comfyui/…` model tree the control panels list and copy from.
    pub model_bucket: &'static str,
    /// S3 bucket for generated input/output artifacts.
    pub io_bucket: &'static str,
    /// Websocket the server announces new files on, such as `wss://…`. Empty
    /// means the frontend doesn't listen.
    pub ws: &'static str,
    /// How many image thumbnails the outputs page loads at once. Empty or
    /// invalid means the default.
    pub thumb_batch: &'static str,
}

pub const ENV: Env = Env {
    api_local: match option_env!("PLAP_API_LOCAL") {
        Some(v) => v,
        None => "http://127.0.0.1:9001",
    },
    api_remote: match option_env!("PLAP_API_REMOTE") {
        Some(v) => v,
        None => "http://127.0.0.1:9001",
    },
    model_bucket: match option_env!("PLAP_MODEL_BUCKET") {
        Some(v) => v,
        None => "example-models-bucket",
    },
    io_bucket: match option_env!("PLAP_IO_BUCKET") {
        Some(v) => v,
        None => "example-output-bucket",
    },
    ws: match option_env!("PLAP_WS") {
        Some(v) => v,
        None => "",
    },
    thumb_batch: match option_env!("PLAP_THUMB_BATCH") {
        Some(v) => v,
        None => "10",
    },
};

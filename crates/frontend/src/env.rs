//! Build-time configuration, baked into the wasm bundle.
//!
//! Values are read from `.env.frontend.example` at the workspace root by `build.rs`
//! and passed in via `option_env!`. Nothing here is secret — it all ships to the
//! browser. Each field falls back to the dev default below when its key is unset.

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
        None => "virginia-ramadoka",
    },
    io_bucket: match option_env!("PLAP_IO_BUCKET") {
        Some(v) => v,
        None => "ap3.ramadoka.com",
    },
    ws: match option_env!("PLAP_WS") {
        Some(v) => v,
        None => "",
    },
};

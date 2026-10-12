use leptos::prelude::window;
use wasm_bindgen_futures::JsFuture;

/// Puts `text` on the system clipboard.
pub async fn copy(text: &str) -> Result<(), String> {
    let window = window();
    // outside https and localhost the browser has no clipboard at all
    if !window.is_secure_context() {
        return Err("the clipboard needs https or localhost".to_string());
    }
    JsFuture::from(window.navigator().clipboard().write_text(text))
        .await
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

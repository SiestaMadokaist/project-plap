use leptos::prelude::window;
use wasm_bindgen_futures::JsFuture;

/// What the system clipboard holds as text.
pub async fn read() -> Result<String, String> {
    let window = window();
    if !window.is_secure_context() {
        return Err("the clipboard needs https or localhost".to_string());
    }
    let text = JsFuture::from(window.navigator().clipboard().read_text())
        .await
        .map_err(|_| "the browser didn't allow reading the clipboard".to_string())?;
    Ok(text.as_string().unwrap_or_default())
}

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

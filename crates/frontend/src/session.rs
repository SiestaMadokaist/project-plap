//! Where the session JWT lives on the client: `localStorage`.
//!
//! `localStorage` is readable by any script on the origin, so a stored JWT is exposed
//! to XSS. That is the accepted trade-off here (no SSR, no cookie backend); keep the
//! token short-lived server-side and treat any `NotAllowed` from the API as "re-login".

use gloo_storage::{LocalStorage, Storage};
use leptos::prelude::window;
use pkg::auth::claims::{AuthClaims, JWT};

const JWT_KEY: &str = "plap.jwt";

/// The stored session token, if there is a non-empty one.
pub fn load() -> Option<JWT> {
    LocalStorage::get::<String>(JWT_KEY)
        .ok()
        .filter(|s| !s.is_empty())
        .map(JWT)
}

pub fn save(jwt: &JWT) {
    let _ = LocalStorage::set(JWT_KEY, &jwt.0);
}

/// The claims inside the token, `None` if it can't be read. The signature isn't
/// checked (only the server can), so use this for display only.
pub fn claims(jwt: &JWT) -> Option<AuthClaims> {
    let payload = jwt.0.split('.').nth(1)?;
    // `atob` wants plain base64, and returns one char per byte
    let base64 = payload.replace('-', "+").replace('_', "/");
    let binary = window().atob(&base64).ok()?;
    let bytes: Vec<u8> = binary.chars().map(|c| c as u8).collect();
    serde_json::from_slice(&bytes).ok()
}

pub fn clear() {
    LocalStorage::delete(JWT_KEY);
}

//! Settings the browser keeps, followed across tabs.

use std::borrow::Cow;

use leptos::prelude::*;

/// A signal of the setting kept under `key`, as `load` reads it, read again when another
/// tab writes it. Writing it is up to the caller.
pub fn use_stored<T>(
    key: impl Into<Cow<'static, str>>,
    load: impl Fn() -> T + 'static,
) -> RwSignal<T>
where
    T: Send + Sync + 'static,
{
    let key = key.into();
    let value = RwSignal::new(load());
    // the browser tells every tab but the one that wrote
    let listener = window_event_listener(leptos::ev::storage, move |ev| {
        // no key: the whole storage was cleared
        if ev.key().is_none_or(|changed| changed == key) {
            value.try_set(load());
        }
    });
    on_cleanup(move || listener.remove());
    value
}

use std::time::Duration;

use leptos::prelude::*;

/// Wraps `action` so it runs once `delay` has passed without another call. A
/// pending run is cancelled when the calling component is unmounted.
pub fn debounced(delay: Duration, action: impl Fn() + Copy + 'static) -> impl Fn() + Copy {
    let pending = StoredValue::new(None::<TimeoutHandle>);
    let cancel = move || {
        if let Some(handle) = pending.try_update_value(Option::take).flatten() {
            handle.clear();
        }
    };
    on_cleanup(cancel);

    move || {
        cancel();
        pending.set_value(set_timeout_with_handle(action, delay).ok());
    }
}

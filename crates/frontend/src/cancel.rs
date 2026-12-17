//! A request that can be called off once it is on its way.

use std::sync::atomic::{AtomicU64, Ordering};

use send_wrapper::SendWrapper;
use web_sys::{AbortController, AbortSignal};

/// Calls off a request: the browser drops the connection, and a server that
/// notices stops working for it.
#[derive(Clone)]
pub struct Cancel {
    /// tells this one from the one that replaced it
    id: u64,
    // a page runs on one thread, which is all `SendWrapper` asks for; it is
    // needed because signals can only hold what is `Send`
    controller: SendWrapper<AbortController>,
}

impl Cancel {
    pub fn new() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            // can't fail in a browser that has `fetch`
            controller: SendWrapper::new(AbortController::new().expect("an abort controller")),
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    /// to give to the request
    pub fn signal(&self) -> AbortSignal {
        self.controller.signal()
    }

    /// Calls the request off.
    pub fn abort(&self) {
        self.controller.abort();
    }
}

impl Default for Cancel {
    fn default() -> Self {
        Self::new()
    }
}

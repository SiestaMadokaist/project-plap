/// Why `ring` came back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ring {
    /// the connection is (again) open: something may have been queued while it was not
    Connected,
    /// the server says there is work
    Work,
}

/// The websocket a worker listens on.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait Doorbell {
    /// Waits for the next ring. It connects, pings, and reconnects with a growing delay by itself,
    /// for as long as it takes: it has no error, and with no server it just never comes back.
    ///
    /// **Must be safe to drop while waiting**: the caller races it against its poll timer.
    async fn ring(&mut self) -> Ring;
}

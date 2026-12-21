//! `RemoteShell` over russh: password login, one command.

use domain::{
    commands::dash::{DashInstanceId, DashSshEndpoint},
    errors::DomainError,
};

use crate::application::ports::clients::remote_shell::RemoteShell;

/// Connect, log in, run and close within this, or give up: the request behind it has under 30 s.
pub const SSH_TIMEOUT_SECONDS: u64 = 15;

/// Holds nothing: a Lambda keeps no known hosts between calls.
// PARKED(dash-host-key): any host key is accepted, so someone on the path could take the password
// and the token. See `todos/parked.md`.
#[derive(Default)]
pub struct RusshShell {}

impl RemoteShell for RusshShell {
    async fn run(
        &self,
        _instance: &DashInstanceId,
        _host: &DashSshEndpoint,
        _command: &str,
        _stdin: &[u8],
    ) -> Result<(), DomainError> {
        todo!(
            "ssh: connect, password auth, exec, write stdin, eof, exit status, within the timeout"
        )
    }
}

use domain::{
    commands::dash::{DashInstanceId, DashSshEndpoint},
    errors::DomainError,
};

/// Running one command on a rented machine.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait RemoteShell {
    /// Logs in with the endpoint's password, runs `command` with `stdin` written to it and closed,
    /// and waits for it to exit. A login or connection failure and a non-zero exit are errors.
    /// **Neither the password nor `stdin` is ever in an error or a log.**
    async fn run(
        &self,
        instance: &DashInstanceId,
        host: &DashSshEndpoint,
        command: &str,
        stdin: &[u8],
    ) -> Result<(), DomainError>;
}

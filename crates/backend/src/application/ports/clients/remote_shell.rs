use domain::{
    commands::{
        dash::{DashInstanceId, DashSshEndpoint},
        ssh::SshTarget,
    },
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

    /// As `run`, for a machine the owner gave a login for (`SshTarget`): with its password, or
    /// with a private key. When `target.host_key` is set, a machine that shows another host key
    /// is refused (`NotAllowed`) **before** any password or key is offered. Same limits as
    /// `run`: one timeout for connect, login and command, a non-zero exit is an error, and
    /// **neither the password, the key nor `stdin` is ever in an error or a log.**
    ///
    /// A skeleton beside `run`, which dash's init still uses: when it is implemented, `run`
    /// becomes a call to it (a dash endpoint is a `Password` target), and one of them goes.
    async fn run_as(
        &self,
        target: &SshTarget,
        command: &str,
        stdin: &[u8],
    ) -> Result<(), DomainError>;
}

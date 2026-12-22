//! `RemoteShell` over russh: password or key login, one command.

use std::{sync::Arc, time::Duration};

use domain::{
    commands::{
        dash::{DashInstanceId, DashSshEndpoint},
        ssh::{HostKey, SshLogin, SshTarget},
    },
    errors::DomainError,
};
use russh::{
    client,
    keys::{decode_secret_key, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
    ChannelMsg, Disconnect,
};

use crate::application::ports::clients::remote_shell::RemoteShell;

/// Connect, log in, run and close within this, or give up: the request behind it has 29 s (terraform/lambda.tf).
pub const SSH_TIMEOUT_SECONDS: u64 = 15;

/// Holds nothing: a Lambda keeps no known hosts between calls.
// PARKED(dash-host-key): any host key is accepted, so someone on the path could take the password
// and the token. See `todos/parked.md`.
#[derive(Debug, Default)]
pub struct RusshShell {}

/// Takes any host key, unless one is pinned.
struct AnyHost {
    pinned: Option<HostKey>,
}

impl client::Handler for AnyHost {
    type Error = russh::Error;

    /// `false` ends the handshake (`UnknownKey`), before anything is offered to log in with.
    async fn check_server_key(
        &mut self,
        shown: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let Some(pinned) = &self.pinned else {
            return Ok(true);
        };
        let fingerprint = match shown {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.fingerprint(HashAlg::Sha256),
            PublicKeyOrCertificate::Certificate(cert) => {
                cert.public_key().fingerprint(HashAlg::Sha256)
            }
        };
        Ok(fingerprint.to_string() == pinned.0)
    }
}

/// russh's errors name the step and the protocol, not what was sent
fn failed(step: &str, e: russh::Error) -> DomainError {
    DomainError::Disconnected(format!("ssh {step}: {e}"))
}

/// Connects, and logs in as the target says.
async fn log_in(target: &SshTarget) -> Result<client::Handle<AnyHost>, DomainError> {
    let config = Arc::new(client::Config::default());
    let handler = AnyHost {
        pinned: target.host_key.clone(),
    };
    let mut session = client::connect(config, (target.ip, target.port), handler)
        .await
        .map_err(|e| match e {
            russh::Error::UnknownKey => DomainError::NotAllowed(
                "logging in: the machine showed another host key than the one given".into(),
            ),
            e => failed("connect", e),
        })?;
    let (auth, offered) = match &target.login {
        SshLogin::Password { username, password } => (
            session.authenticate_password(username, password).await,
            "password",
        ),
        SshLogin::Key { username, privkey } => {
            let key = decode_secret_key(&privkey.0, None).map_err(|_| {
                DomainError::ValidationError("not a private key without a passphrase".into())
            })?;
            // only an RSA key uses it: the newest hash the machine takes
            let hash = session
                .best_supported_rsa_hash()
                .await
                .map_err(|e| failed("login", e))?
                .flatten();
            let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
            (session.authenticate_publickey(username, key).await, "key")
        }
    };
    if !auth.map_err(|e| failed("login", e))?.success() {
        return Err(DomainError::NotAllowed(format!(
            "logging in: the machine refused the {offered}"
        )));
    }
    Ok(session)
}

async fn run_once(target: &SshTarget, command: &str, stdin: &[u8]) -> Result<(), DomainError> {
    let session = log_in(target).await?;
    let mut channel = session
        .channel_open_session()
        .await
        .map_err(|e| failed("session", e))?;
    channel
        .exec(true, command)
        .await
        .map_err(|e| failed("exec", e))?;
    channel.data(stdin).await.map_err(|e| failed("stdin", e))?;
    channel.eof().await.map_err(|e| failed("stdin", e))?;

    let mut status = None;
    while let Some(message) = channel.wait().await {
        if let ChannelMsg::ExitStatus { exit_status } = message {
            status = Some(exit_status);
        }
    }
    // the command is done either way
    let _ = session
        .disconnect(Disconnect::ByApplication, "", "en")
        .await;
    match status {
        Some(0) => Ok(()),
        Some(code) => Err(DomainError::ApiError(format!(
            "the command on the machine exited with {code}"
        ))),
        None => Err(DomainError::ApiError(
            "the machine closed without an exit status".into(),
        )),
    }
}

/// `run_once` within `SSH_TIMEOUT_SECONDS`; `machine` names it in the error.
async fn run_limited(
    machine: impl std::fmt::Display,
    target: &SshTarget,
    command: &str,
    stdin: &[u8],
) -> Result<(), DomainError> {
    let limit = Duration::from_secs(SSH_TIMEOUT_SECONDS);
    tokio::time::timeout(limit, run_once(target, command, stdin))
        .await
        .unwrap_or_else(|_| {
            Err(DomainError::Disconnected(format!(
                "ssh to {machine} took over {SSH_TIMEOUT_SECONDS} s"
            )))
        })
}

impl RemoteShell for RusshShell {
    async fn run(
        &self,
        instance: &DashInstanceId,
        host: &DashSshEndpoint,
        command: &str,
        stdin: &[u8],
    ) -> Result<(), DomainError> {
        let target = SshTarget {
            ip: host.ip,
            port: host.port,
            login: SshLogin::Password {
                username: host.username.clone(),
                password: host.password.clone(),
            },
            host_key: None,
        };
        run_limited(instance, &target, command, stdin).await
    }

    async fn run_as(
        &self,
        target: &SshTarget,
        command: &str,
        stdin: &[u8],
    ) -> Result<(), DomainError> {
        let machine = format!("{}:{}", target.ip, target.port);
        run_limited(machine, target, command, stdin).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use russh::{
        keys::{ssh_key::private::Ed25519Keypair, PrivateKey},
        server::{self, Auth, Msg, Server as _, Session},
        Channel, ChannelId,
    };

    use super::*;

    /// what the stand-in machine was sent
    #[derive(Default)]
    struct Seen {
        command: Vec<u8>,
        stdin: Vec<u8>,
    }

    #[derive(Clone)]
    struct Machine {
        seen: Arc<Mutex<Seen>>,
        exit: u32,
    }

    impl server::Server for Machine {
        type Handler = Machine;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Machine {
            self.clone()
        }
    }

    impl server::Handler for Machine {
        type Error = russh::Error;

        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            Ok(if user == "ubuntu" && password == "right" {
                Auth::Accept
            } else {
                Auth::reject()
            })
        }

        async fn channel_open_session(
            &mut self,
            _: Channel<Msg>,
            reply: server::ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn exec_request(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            self.seen.lock().unwrap().command = data.to_vec();
            session.channel_success(channel)?;
            Ok(())
        }

        async fn data(
            &mut self,
            _: ChannelId,
            data: &[u8],
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            self.seen.lock().unwrap().stdin.extend_from_slice(data);
            Ok(())
        }

        async fn channel_eof(
            &mut self,
            channel: ChannelId,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            session.exit_status_request(channel, self.exit)?;
            session.close(channel)?;
            Ok(())
        }
    }

    async fn machine(exit: u32) -> (DashSshEndpoint, Arc<Mutex<Seen>>) {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let mut server = Machine {
            seen: seen.clone(),
            exit,
        };
        let config = Arc::new(server::Config {
            keys: vec![PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]))],
            auth_rejection_time: Duration::from_millis(1),
            ..Default::default()
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { server.run_on_socket(config, &listener).await });
        let host = DashSshEndpoint {
            ip: "127.0.0.1".parse().unwrap(),
            port,
            username: "ubuntu".into(),
            password: "right".into(),
            unreachable_reason: None,
        };
        (host, seen)
    }

    async fn run(host: &DashSshEndpoint) -> Result<(), DomainError> {
        RusshShell::default()
            .run(&DashInstanceId("i-a".into()), host, "start it", b"{secret}")
            .await
    }

    #[tokio::test]
    async fn it_logs_in_runs_the_command_and_writes_stdin() {
        let (host, seen) = machine(0).await;
        run(&host).await.unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.command, b"start it");
        assert_eq!(seen.stdin, b"{secret}");
    }

    #[tokio::test]
    async fn a_failed_command_is_an_error_without_the_input() {
        let (host, _) = machine(3).await;
        let error = run(&host).await.unwrap_err().to_string();
        assert!(error.contains('3') && !error.contains("secret"), "{error}");
    }

    #[tokio::test]
    async fn a_wrong_password_is_refused() {
        let (mut host, _) = machine(0).await;
        host.password = "wrong".into();
        assert!(matches!(run(&host).await, Err(DomainError::NotAllowed(_))));
    }
}

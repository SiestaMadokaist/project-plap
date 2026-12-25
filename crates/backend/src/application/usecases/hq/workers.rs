//! The workers' slots: rented machines are set up and renewed here (`/hq/workers/*`).

pub mod dash_instances;
pub mod init;
pub mod list;
pub mod mint_token;
pub mod renew;
pub mod reset;

use std::net::IpAddr;

use domain::{
    commands::{
        dash::DashInstanceId,
        ssh::{HostKey, SshLogin, SshProvider, SshTarget},
    },
    ctx::Context,
    errors::DomainError,
    worker::{WorkerInstanceId, DASH_VENDOR},
};
use dto::resources::workers::{InitSshLogin, SshAccess};

use crate::application::ports::{
    clients::{dash::DashClient, ssh_keys::SshKeys},
    repository::{
        container::HasUser, error::RepositoryError, user::UserRepository, worker::WorkerError,
    },
};

/// Setting a machine up hands it a token and our files: the owner only, not every creator.
async fn assert_owner<R: HasUser>(repos: &R, ctx: &Context) -> Result<(), DomainError> {
    let auth = ctx
        .auth()
        .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
    if !repos.user().get(&auth.username).await?.is_owner {
        return Err(DomainError::NotAllowed(
            "only the owner can set a machine up".into(),
        ));
    }
    Ok(())
}

/// Where an external machine's login comes from.
#[derive(Debug)]
enum LoginSource<'a> {
    Given(&'a SshAccess),
    DashApi,
}

/// What the request gives wins. With nothing given, only `DASH_VENDOR` can be asked; any other
/// vendor is `ValidationError`.
fn login_source<'a>(
    vendor: &SshProvider,
    ssh: Option<&'a SshAccess>,
) -> Result<LoginSource<'a>, DomainError> {
    match ssh {
        Some(access) => Ok(LoginSource::Given(access)),
        None if vendor.0 == DASH_VENDOR => Ok(LoginSource::DashApi),
        None => Err(DomainError::ValidationError(format!(
            "{vendor} has no api to ask: give `ssh`"
        ))),
    }
}

/// How to reach an external machine, from `login_source`. A machine dash says is still booting
/// is `Prerequisite`.
async fn external_target<K: SshKeys, D: DashClient>(
    keys: &K,
    dash: &D,
    vendor: &SshProvider,
    instance: &WorkerInstanceId,
    ssh: Option<&SshAccess>,
) -> Result<SshTarget, DomainError> {
    match login_source(vendor, ssh)? {
        LoginSource::Given(access) => {
            assert_public_address(access.ip, access.port)?;
            ssh_target(
                keys,
                vendor,
                access.ip,
                access.port,
                &access.login,
                &access.host_key,
            )
            .await
        }
        LoginSource::DashApi => {
            let endpoint = dash
                .ssh_endpoint(&DashInstanceId(instance.0.clone()))
                .await?;
            if !endpoint.is_reachable() {
                return Err(DomainError::Prerequisite(
                    "the machine is still booting: try again".into(),
                ));
            }
            Ok(SshTarget {
                ip: endpoint.ip,
                port: endpoint.port,
                login: SshLogin::Password {
                    username: endpoint.username,
                    password: endpoint.password,
                },
                host_key: None,
            })
        }
    }
}

fn conflict(message: String) -> DomainError {
    let error: WorkerError = RepositoryError::Conflict(message);
    error.into()
}

/// Refuses an address that is not public, before any login is looked at.
fn assert_public_address(ip: IpAddr, port: u16) -> Result<(), DomainError> {
    // the check is the target's, and only reads the address: no login yet
    SshTarget {
        ip,
        port,
        login: SshLogin::Password {
            username: String::new(),
            password: String::new(),
        },
        host_key: None,
    }
    .assert_public()
}

/// The request's login as the one `RemoteShell` takes, reading the provider's key if it needs one.
async fn ssh_target<K: SshKeys>(
    keys: &K,
    provider: &SshProvider,
    ip: IpAddr,
    port: u16,
    login: &InitSshLogin,
    host_key: &Option<HostKey>,
) -> Result<SshTarget, DomainError> {
    let login = match login {
        InitSshLogin::Password { username, password } => SshLogin::Password {
            username: username.clone(),
            password: password.clone(),
        },
        InitSshLogin::Key { username } => {
            let privkey = keys.key(provider).await.map_err(|e| match e {
                DomainError::NotFound => DomainError::Prerequisite(format!(
                    "no ssh key for {provider}: upload it to worker/sshkey/{provider}"
                )),
                e => e,
            })?;
            SshLogin::Key {
                username: username.clone(),
                privkey,
            }
        }
    };
    Ok(SshTarget {
        ip,
        port,
        login,
        host_key: host_key.clone(),
    })
}

#[cfg(test)]
mod login_tests {
    use super::*;

    #[test]
    fn only_dash_can_be_asked_for_a_login() {
        let provider = |v: &str| SshProvider(v.into());
        assert!(matches!(
            login_source(&provider("dash"), None),
            Ok(LoginSource::DashApi)
        ));
        assert!(login_source(&provider("rackloom"), None).is_err());
        let access = SshAccess {
            ip: "8.8.8.8".parse().unwrap(),
            port: 22,
            login: InitSshLogin::Key {
                username: "root".into(),
            },
            host_key: None,
        };
        // what the request gives wins, dash too
        assert!(matches!(
            login_source(&provider("dash"), Some(&access)),
            Ok(LoginSource::Given(_))
        ));
    }
}

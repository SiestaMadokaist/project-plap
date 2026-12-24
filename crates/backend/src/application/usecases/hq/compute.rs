//! The GPU instances, for the people who run them: through plap-ec2, as the api.

pub mod control;
pub mod dash_init;
pub mod dash_renew;
pub mod dash_spawn;
pub mod list;
pub mod spawn;
pub mod ssh_init;
pub mod ssh_renew;
pub mod ssh_reset;

use std::net::IpAddr;

use domain::{
    commands::ssh::{HostKey, SshLogin, SshProvider, SshTarget},
    ctx::Context,
    errors::DomainError,
    user::Role,
    worker::{startup::token_lifetime, Worker},
};
use dto::resources::ssh::InitSshLogin;
use pkg::{auth::claims::JWT, types::time::Timestamp};

use crate::application::ports::{
    clients::{ssh_keys::SshKeys, worker_token::WorkerTokenIssuer},
    repository::{
        container::HasUser,
        error::RepositoryError,
        user::UserRepository,
        worker::{WorkerError, WorkerRepository},
    },
};

/// Starting and ending machines costs money, so for now it is for creators only (which is all of
/// us). A worker or the api calls plap-ec2 itself, not this.
pub async fn assert_creator<R: HasUser>(repos: &R, ctx: &Context) -> Result<(), DomainError> {
    let auth = ctx
        .auth()
        .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
    let user = repos.user().get(&auth.username).await?;
    if user.role != Role::Creator {
        return Err(DomainError::NotAllowed(
            "only a creator can use compute".into(),
        ));
    }
    Ok(())
}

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

/// Moves a held slot to its next generation with a full lifetime, and makes the token for it,
/// with when that stops working. **Every older token is refused once this has written**, even if
/// it then fails.
async fn renewed_token<W: WorkerRepository, I: WorkerTokenIssuer>(
    workers: &W,
    issuer: &I,
    slot: &Worker,
    now: Timestamp,
) -> Result<(JWT, Timestamp), DomainError> {
    let renewed = workers
        .renew_generation(&slot.id, slot.generation, now)
        .await?
        .ok_or_else(|| {
            conflict(format!(
                "{} changed while being renewed: try again",
                slot.id
            ))
        })?;
    let lifetime = token_lifetime(&renewed, now)
        .ok_or_else(|| DomainError::Prerequisite(format!("{} has no lifetime", renewed.id)))?;
    let token = issuer.issue(&renewed.id, renewed.generation, lifetime)?;
    Ok((token, Timestamp(now.0.saturating_add(lifetime.0))))
}

/// The address the caller is on, for the firewall. A spawn, a start or a reboot that can't let it in
/// is refused: what it started, nobody could reach, and it would only cost money.
pub fn need_ip(ip: Option<IpAddr>) -> Result<IpAddr, DomainError> {
    ip.ok_or_else(|| {
        DomainError::ValidationError("could not read your ip address, so it can't be let in".into())
    })
}

/// Shared by the usecases' tests: a user, clients that are mocks, a context.
#[cfg(test)]
pub mod fixtures {
    use domain::{
        commands::compute::{ComputeInstance, ComputeInstanceID, GpuPreset, LaunchTemplate},
        user::{Role, User},
    };
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, time::Timestamp},
    };

    use super::*;
    use crate::application::ports::{
        clients::{
            compute::MockComputeClient,
            container::{HasCompute, HasGpuPreset},
        },
        repository::user::MockUserRepository,
    };

    pub struct Repos(pub MockUserRepository);

    impl HasUser for Repos {
        type User = MockUserRepository;
        fn user(&self) -> &Self::User {
            &self.0
        }
    }

    pub struct Clients {
        pub compute: MockComputeClient,
        pub preset: GpuPreset,
    }

    impl HasCompute for Clients {
        type Compute = MockComputeClient;
        fn compute(&self) -> &Self::Compute {
            &self.compute
        }
    }

    impl HasGpuPreset for Clients {
        fn gpu_preset(&self) -> &GpuPreset {
            &self.preset
        }
    }

    impl Clients {
        pub fn new(compute: MockComputeClient) -> Self {
            Self {
                compute,
                preset: GpuPreset {
                    image_id: None,
                    launch_template: Some(LaunchTemplate {
                        id: "lt-0123456789abcdef0".into(),
                        version: Some("3".into()),
                    }),
                },
            }
        }
    }

    pub fn alice() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(
            claims,
            TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4()),
        )
    }

    pub fn guest() -> Context {
        Context::guest(TraceId::new(
            TraceFlag::ServerGenerated,
            uuid::Uuid::new_v4(),
        ))
    }

    /// alice, with `role`
    pub fn repos(role: Role) -> Repos {
        let mut users = MockUserRepository::new();
        users
            .expect_get()
            .withf(|id| id.0 == "alice")
            .returning(move |_| {
                Ok(User {
                    username: Username("alice".into()),
                    activated_at: Some(Timestamp(1)),
                    address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
                    created_at: Timestamp(1),
                    last_login: None,
                    role,
                    models: vec![],
                    attribution_ttl: None,
                    is_owner: false,
                })
            });
        Repos(users)
    }

    pub fn instance(id: &str, status: &str) -> ComputeInstance {
        ComputeInstance {
            ip: None,
            id: ComputeInstanceID(id.into()),
            is_spot: false,
            status: status.into(),
            tipe: "g6.xlarge".into(),
            owner: None,
        }
    }

    pub fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }
}

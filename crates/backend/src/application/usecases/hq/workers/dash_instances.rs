use domain::{
    commands::dash::DashInstance, ctx::Context, errors::DomainError, worker::WorkerInstanceId,
};
use dto::resources::workers::{DashMachine, ListDashMachinesResponse};
use pkg::{trait_clients, trait_repos};

use super::assert_owner;
use crate::application::ports::{
    clients::{container::HasDash, dash::DashClient},
    repository::container::HasUser,
    usecase::UsecaseAPI,
};

trait_repos!(DashInstancesRepos, HasUser);
trait_clients!(DashInstancesClients, HasDash);

/// `GET /hq/workers/dash/instances`: the owner only. The dash machines that are running, asked
/// of dash each time.
pub struct DashInstancesSvc<'a, R: DashInstancesRepos, C: DashInstancesClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
}

impl<'a, R: DashInstancesRepos, C: DashInstancesClients> DashInstancesSvc<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, ctx: &'a Context) -> Self {
        Self {
            repos,
            clients,
            ctx,
        }
    }
}

impl<R: DashInstancesRepos, C: DashInstancesClients> UsecaseAPI<ListDashMachinesResponse>
    for DashInstancesSvc<'_, R, C>
{
    async fn exec(&self) -> Result<ListDashMachinesResponse, DomainError> {
        assert_owner(self.repos, self.ctx).await?;
        let instances = self.clients.dash().list().await?;
        Ok(ListDashMachinesResponse {
            machines: instances.into_iter().map(shown).collect(),
        })
    }
}

fn shown(instance: DashInstance) -> DashMachine {
    DashMachine {
        instance_id: WorkerInstanceId(instance.id.0),
        name: instance.name,
        product: instance.product,
        billing: instance.billing,
        gpu_count: instance.gpu_count,
        vram_gb: instance.vram_gb,
        hourly_cents: instance.hourly_cents,
    }
}

#[cfg(test)]
mod tests {
    use domain::user::{Role, User};
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::{crypto::Eth0x, time::Timestamp},
    };

    use super::*;
    use crate::application::ports::{
        clients::dash::MockDashClient, repository::user::MockUserRepository,
    };

    struct Repos(MockUserRepository);
    impl HasUser for Repos {
        type User = MockUserRepository;
        fn user(&self) -> &Self::User {
            &self.0
        }
    }

    struct Clients(MockDashClient);
    impl HasDash for Clients {
        type Dash = MockDashClient;
        fn dash(&self) -> &Self::Dash {
            &self.0
        }
    }

    #[tokio::test]
    async fn dash_is_not_asked_for_anyone_but_the_owner() {
        let mut users = MockUserRepository::new();
        users.expect_get().returning(|_| {
            Ok(User {
                username: Username("bob".into()),
                activated_at: None,
                address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
                created_at: Timestamp(1),
                last_login: None,
                role: Role::Creator,
                models: vec![],
                attribution_ttl: None,
                is_owner: false,
            })
        });
        let claims = AuthClaims {
            username: Username("bob".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        let ctx = Context::new(
            claims,
            TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4()),
        );
        // a mock with nothing expected: asking it would fail the test
        let (repos, clients) = (Repos(users), Clients(MockDashClient::new()));
        let out = DashInstancesSvc::new(&repos, &clients, &ctx).exec().await;
        assert!(matches!(out, Err(DomainError::NotAllowed(_))));
    }
}

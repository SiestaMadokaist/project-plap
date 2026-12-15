use domain::{ctx::Context, errors::DomainError};
use dto::resources::computes::{ComputeListResponse, InstanceListPayload};
use pkg::macros::{trait_clients, trait_repos};

use super::assert_creator;
use crate::application::ports::{
    clients::{compute::ComputeClient, container::HasCompute},
    repository::container::HasUser,
    usecase::UsecaseAPI,
};

trait_repos!(InstanceListRepos, HasUser);
trait_clients!(InstanceListClients, HasCompute);

/// The GPU instances there are: what the other calls take the ids to act on from.
pub struct InstanceListSvc<'a, R: InstanceListRepos, C: InstanceListClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
}

impl<'a, R: InstanceListRepos, C: InstanceListClients> InstanceListSvc<'a, R, C> {
    pub fn new(repos: &'a R, clients: &'a C, ctx: &'a Context, _: InstanceListPayload) -> Self {
        Self {
            repos,
            clients,
            ctx,
        }
    }
}

impl<R: InstanceListRepos, C: InstanceListClients> UsecaseAPI<ComputeListResponse>
    for InstanceListSvc<'_, R, C>
{
    async fn exec(&self) -> Result<ComputeListResponse, DomainError> {
        assert_creator(self.repos, self.ctx).await?;
        let instances = self.clients.compute().list().await?;
        Ok(ComputeListResponse { instances })
    }
}

#[cfg(test)]
mod tests {
    use domain::user::Role;

    use super::*;
    use crate::application::{
        ports::clients::compute::MockComputeClient, usecases::hq::compute::fixtures::*,
    };

    async fn list(
        role: Role,
        compute: MockComputeClient,
        ctx: &Context,
    ) -> Result<ComputeListResponse, DomainError> {
        let (repos, clients) = (repos(role), Clients::new(compute));
        InstanceListSvc::new(&repos, &clients, ctx, InstanceListPayload {})
            .exec()
            .await
    }

    #[tokio::test]
    async fn gives_what_the_control_plane_lists() {
        let mut compute = MockComputeClient::new();
        compute
            .expect_list()
            .once()
            .returning(|| Ok(vec![instance("i-1", "running"), instance("i-2", "pending")]));
        let listed = list(Role::Creator, compute, &alice()).await.unwrap();
        let ids: Vec<_> = listed.instances.iter().map(|i| i.id.0.as_str()).collect();
        assert_eq!(ids, ["i-1", "i-2"]);
    }

    #[tokio::test]
    async fn only_a_creator_is_let_see_them() {
        // a mock without expectations panics if it is called
        for role in [Role::Worker, Role::Api] {
            let result = list(role, MockComputeClient::new(), &alice()).await;
            assert!(
                matches!(result, Err(DomainError::NotAllowed(_))),
                "{role:?}"
            );
        }
        let result = list(Role::Creator, MockComputeClient::new(), &guest()).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}

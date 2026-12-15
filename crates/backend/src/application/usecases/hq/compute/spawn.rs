use std::net::IpAddr;

use domain::{commands::compute::SpawnRequest, ctx::Context, errors::DomainError};
use dto::resources::computes::{ComputeDTO, SpawnPayload};
use pkg::macros::{trait_clients, trait_repos};

use super::{assert_creator, need_ip};
use crate::application::ports::{
    clients::{
        compute::ComputeClient,
        container::{HasCompute, HasGpuPreset},
    },
    repository::container::HasUser,
    usecase::UsecaseAPI,
};

trait_repos!(SpawnRepos, HasUser);
trait_clients!(SpawnClients, HasCompute, HasGpuPreset);

/// Launches a GPU instance, from what the api is set up to launch, and lets the caller's address
/// in the firewall first. Without an address to let in, nothing is launched.
pub struct SpawnSvc<'a, R: SpawnRepos, C: SpawnClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: SpawnPayload,
    /// where the request came from
    ip: Option<IpAddr>,
}

impl<'a, R: SpawnRepos, C: SpawnClients> SpawnSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: SpawnPayload,
        ip: Option<IpAddr>,
    ) -> Self {
        Self {
            repos,
            clients,
            ctx,
            payload,
            ip,
        }
    }
}

impl<R: SpawnRepos, C: SpawnClients> UsecaseAPI<ComputeDTO> for SpawnSvc<'_, R, C> {
    async fn exec(&self) -> Result<ComputeDTO, DomainError> {
        assert_creator(self.repos, self.ctx).await?;
        let ip = need_ip(self.ip)?;
        let preset = self.clients.gpu_preset();
        if preset.image_id.is_none() && preset.launch_template.is_none() {
            return Err(DomainError::Prerequisite(
                "no GPU launch template or image is set up".into(),
            ));
        }
        let request = SpawnRequest {
            image_id: preset.image_id.clone(),
            instance_type: self.payload.instance_type.clone(),
            launch_template: preset.launch_template.clone(),
            spot: self.payload.spot,
            ip: Some(ip),
        };
        Ok(ComputeDTO(self.clients.compute().spawn(&request).await?))
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        commands::compute::{GpuPreset, LaunchTemplate},
        user::Role,
    };

    use super::*;
    use crate::application::{
        ports::clients::compute::MockComputeClient, usecases::hq::compute::fixtures::*,
    };

    fn payload(instance_type: Option<&str>, spot: bool) -> SpawnPayload {
        SpawnPayload {
            instance_type: instance_type.map(Into::into),
            spot,
        }
    }

    async fn spawn(
        role: Role,
        clients: Clients,
        payload: SpawnPayload,
        from: Option<IpAddr>,
    ) -> Result<ComputeDTO, DomainError> {
        let repos = repos(role);
        SpawnSvc::new(&repos, &clients, &alice(), payload, from)
            .exec()
            .await
    }

    #[tokio::test]
    async fn launches_from_the_apis_template_for_the_instance_type_asked_and_lets_the_caller_in() {
        let mut compute = MockComputeClient::new();
        compute
            .expect_spawn()
            .once()
            .withf(|r| {
                r.instance_type.as_deref() == Some("g6.xlarge")
                    && r.spot
                    && r.image_id.is_none()
                    && r.launch_template
                        == Some(LaunchTemplate {
                            id: "lt-0123456789abcdef0".into(),
                            version: Some("3".into()),
                        })
                    && r.ip == ip("203.0.113.7")
            })
            .returning(|_| Ok(instance("i-1", "pending")));
        let from = ip("203.0.113.7");
        let launched = spawn(
            Role::Creator,
            Clients::new(compute),
            payload(Some("g6.xlarge"), true),
            from,
        )
        .await
        .unwrap();
        assert_eq!(launched.0.status, "pending");
    }

    #[tokio::test]
    async fn an_image_can_be_the_setting_as_well() {
        let mut compute = MockComputeClient::new();
        compute
            .expect_spawn()
            .once()
            .withf(|r| {
                r.image_id.as_deref() == Some("ami-0123456789abcdef0")
                    && r.launch_template.is_none()
                    && r.instance_type.is_none()
                    && !r.spot
            })
            .returning(|_| Ok(instance("i-1", "pending")));
        let mut clients = Clients::new(compute);
        clients.preset = GpuPreset {
            image_id: Some("ami-0123456789abcdef0".into()),
            launch_template: None,
        };
        spawn(
            Role::Creator,
            clients,
            payload(None, false),
            ip("2001:db8::1"),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn without_an_address_to_let_in_nothing_is_launched() {
        // no expectations: a launch would panic
        let clients = Clients::new(MockComputeClient::new());
        let result = spawn(Role::Creator, clients, payload(None, false), None).await;
        assert!(matches!(result, Err(DomainError::ValidationError(m)) if m.contains("ip address")));
    }

    #[tokio::test]
    async fn without_a_place_to_launch_from_nothing_is_launched() {
        let mut clients = Clients::new(MockComputeClient::new());
        clients.preset = GpuPreset::default();
        let result = spawn(
            Role::Creator,
            clients,
            payload(None, false),
            ip("203.0.113.7"),
        )
        .await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }

    #[tokio::test]
    async fn only_a_creator_can_spawn() {
        for role in [Role::Worker, Role::Api] {
            let clients = Clients::new(MockComputeClient::new());
            let result = spawn(role, clients, payload(None, false), ip("203.0.113.7")).await;
            assert!(
                matches!(result, Err(DomainError::NotAllowed(_))),
                "{role:?}"
            );
        }
        let repos = repos(Role::Creator);
        let clients = Clients::new(MockComputeClient::new());
        let result = SpawnSvc::new(
            &repos,
            &clients,
            &guest(),
            payload(None, false),
            ip("203.0.113.7"),
        )
        .exec()
        .await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn what_the_control_plane_refuses_is_passed_on() {
        let mut compute = MockComputeClient::new();
        compute.expect_spawn().returning(|_| {
            Err(DomainError::ValidationError(
                "InstanceType must be one of g6.xlarge".into(),
            ))
        });
        let result = spawn(
            Role::Creator,
            Clients::new(compute),
            payload(Some("p5.48xlarge"), false),
            ip("203.0.113.7"),
        )
        .await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }
}

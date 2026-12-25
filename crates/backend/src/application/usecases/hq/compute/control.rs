use std::net::IpAddr;

use domain::{commands::compute::ComputeCommand, ctx::Context, errors::DomainError};
use dto::resources::computes::{ComputeDTO, InstanceControlPayload};
use pkg::macros::{trait_clients, trait_repos};

use super::{assert_creator, need_ip};
use crate::application::ports::{
    clients::{compute::ComputeClient, container::HasCompute},
    repository::container::HasUser,
    usecase::UsecaseAPI,
};

trait_repos!(InstanceControlRepos, HasUser);
trait_clients!(InstanceControlClients, HasCompute);

/// Starts, stops, reboots or terminates one of the instances `list` gave. A start or a reboot
/// lets the caller's address in the firewall first (it may have changed since the last time), and
/// is refused if that address can't be read.
///
/// # Spec: a start or a reboot counts as activity (not built yet; `todos/feats/workers-are-slots.md`)
///
/// Both refresh the worker's `last_activity`, after the control plane has accepted the call:
/// `worker().touch_activity(owner, now)`, with the worker taken from the instance's `owner` tag
/// (`ComputeInstance::owner`; an instance with no tag is nobody's, so there is nothing to touch).
/// Stop and terminate don't: they say the machine is not wanted.
///
/// Why: a stopped machine is *paused*, and is not ended for being quiet, so it keeps its
/// `last_activity` as old as its last upload. The moment it is started it is up again, and with a
/// 40 minute old `last_activity` it would be past `inactivity_tolerance` on the reaper's next run,
/// before it has booted and loaded its models and uploaded anything. The person who starts or
/// reboots it has just said it is wanted, which is the same kind of signal as an upload.
///
/// - Best effort, as it is in `presign_attributed`: a failed touch is logged and doesn't fail
///   the call, because the machine has already been started and refusing then would leave it so.
///   The cost of a failed touch is that the reaper may end a machine just started.
/// - It moves `last_activity` only. The lifetime is counted from the claim (`Worker::spawned_at`),
///   so a start or a reboot does not extend it: a machine that is stopped and started again is as
///   old as it was. The slot's `generation` and `status` stay as they are.
/// - A start does not give the machine a new token, and that is accepted: its token is made for the
///   same lifetime as the machine (both from the claim), so a machine that is started past it is
///   also past its own lifetime, and the reaper ends it for its age. Nothing here renews a token,
///   and nothing should be built to.
///
/// Needs: `HasWorker` in `InstanceControlRepos`, and a `now`.
pub struct InstanceControlSvc<'a, R: InstanceControlRepos, C: InstanceControlClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    payload: InstanceControlPayload,
    /// where the request came from
    ip: Option<IpAddr>,
}

impl<'a, R: InstanceControlRepos, C: InstanceControlClients> InstanceControlSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        payload: InstanceControlPayload,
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

impl<R: InstanceControlRepos, C: InstanceControlClients> UsecaseAPI<ComputeDTO>
    for InstanceControlSvc<'_, R, C>
{
    async fn exec(&self) -> Result<ComputeDTO, DomainError> {
        assert_creator(self.repos, self.ctx).await?;
        let compute = self.clients.compute();
        let id = &self.payload.instance_id;
        // spec: for Start and Reboot, after the call below has been accepted, touch the worker of
        // the instance it returns (`instance.owner`), best effort
        let instance = match self.payload.command {
            ComputeCommand::Start => compute.start(id, Some(need_ip(self.ip)?)).await?,
            ComputeCommand::Reboot => {
                compute.whitelist(need_ip(self.ip)?).await?;
                compute.reboot(id).await?
            }
            ComputeCommand::Stop => compute.stop(id).await?,
            ComputeCommand::Terminate => compute.terminate(id).await?,
        };
        Ok(ComputeDTO(instance))
    }
}

#[cfg(test)]
mod tests {
    use domain::{commands::compute::ComputeInstanceID, user::Role};
    use mockall::Sequence;

    use super::*;
    use crate::application::{
        ports::clients::compute::MockComputeClient, usecases::hq::compute::fixtures::*,
    };

    async fn control(
        role: Role,
        compute: MockComputeClient,
        command: ComputeCommand,
        from: Option<IpAddr>,
    ) -> Result<ComputeDTO, DomainError> {
        let (repos, clients) = (repos(role), Clients::new(compute));
        let payload = InstanceControlPayload {
            instance_id: ComputeInstanceID("i-1".into()),
            command,
        };
        InstanceControlSvc::new(&repos, &clients, &alice(), payload, from)
            .exec()
            .await
    }

    #[tokio::test]
    async fn start_lets_the_caller_in_as_it_starts() {
        let mut compute = MockComputeClient::new();
        compute
            .expect_start()
            .once()
            .withf(|id, ip| id.0 == "i-1" && *ip == "203.0.113.7".parse::<IpAddr>().ok())
            .returning(|_, _| Ok(instance("i-1", "pending")));
        let started = control(
            Role::Creator,
            compute,
            ComputeCommand::Start,
            ip("203.0.113.7"),
        )
        .await
        .unwrap();
        assert_eq!(started.0.status, "pending");
    }

    #[tokio::test]
    async fn reboot_lets_the_caller_in_before_it_reboots() {
        let mut order = Sequence::new();
        let mut compute = MockComputeClient::new();
        compute
            .expect_whitelist()
            .once()
            .in_sequence(&mut order)
            .withf(|ip| *ip == "203.0.113.7".parse::<IpAddr>().unwrap())
            .returning(|_| Ok(()));
        compute
            .expect_reboot()
            .once()
            .in_sequence(&mut order)
            .withf(|id| id.0 == "i-1")
            .returning(|_| Ok(instance("i-1", "running")));
        control(
            Role::Creator,
            compute,
            ComputeCommand::Reboot,
            ip("203.0.113.7"),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_reboot_that_could_not_let_the_caller_in_does_not_happen() {
        // no reboot expectation: it would panic
        let mut compute = MockComputeClient::new();
        compute
            .expect_whitelist()
            .returning(|_| Err(DomainError::ApiError("down".into())));
        let result = control(
            Role::Creator,
            compute,
            ComputeCommand::Reboot,
            ip("203.0.113.7"),
        )
        .await;
        assert!(matches!(result, Err(DomainError::ApiError(_))));
    }

    #[tokio::test]
    async fn stop_and_terminate_need_no_address() {
        let mut compute = MockComputeClient::new();
        compute
            .expect_stop()
            .once()
            .returning(|_| Ok(instance("i-1", "stopping")));
        let stopped = control(Role::Creator, compute, ComputeCommand::Stop, None).await;
        assert_eq!(stopped.unwrap().0.status, "stopping");
        let mut compute = MockComputeClient::new();
        compute
            .expect_terminate()
            .once()
            .returning(|_| Ok(instance("i-1", "shutting-down")));
        let ended = control(Role::Creator, compute, ComputeCommand::Terminate, None).await;
        assert_eq!(ended.unwrap().0.status, "shutting-down");
    }

    #[tokio::test]
    async fn a_start_or_reboot_that_cannot_read_the_address_is_refused() {
        // mocks without expectations: any call would panic
        for command in [ComputeCommand::Start, ComputeCommand::Reboot] {
            let result = control(Role::Creator, MockComputeClient::new(), command, None).await;
            assert!(
                matches!(result, Err(DomainError::ValidationError(m)) if m.contains("ip address")),
                "{command:?}"
            );
        }
    }

    #[tokio::test]
    async fn only_a_creator_can_control() {
        let all = [
            ComputeCommand::Start,
            ComputeCommand::Stop,
            ComputeCommand::Reboot,
            ComputeCommand::Terminate,
        ];
        for role in [Role::Worker, Role::Api] {
            for command in all {
                let result =
                    control(role, MockComputeClient::new(), command, ip("203.0.113.7")).await;
                assert!(
                    matches!(result, Err(DomainError::NotAllowed(_))),
                    "{role:?} {command:?}"
                );
            }
        }
    }
}

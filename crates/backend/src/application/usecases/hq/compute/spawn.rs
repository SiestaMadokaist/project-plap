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
///
/// # Spec: the slot it takes (not built yet; see `todos/feats/workers-are-slots.md`, step 6)
///
/// A spawn takes one of the workers' slots, rows made by hand in the workers table: how many there
/// are is how many machines can run at once. One spawn is one machine in one slot. The machine is
/// not a user and never logs in: it comes up holding a token the api minted for that slot, and
/// everything it does is as that worker.
///
/// What a spawn adds to what it does today, in this order (the order is the design):
///
/// 1. **Claim a slot.** `worker().claim(Platform::Ec2, now)`: one free slot (`Terminated`),
///    atomically `Starting`, `generation.next()`, `last_activity = now`. None free is `Conflict`
///    ("the limit is reached"), and nothing has been launched or spent. Never a name from the caller.
/// 2. **Why `last_activity` is set here.** So a machine that never uploads anything is counted
///    quiet from its claim (`Worker::reap_verdict`), not never. The claim is the only place besides
///    `presign_attributed` that sets it: that one uses `touch_activity` (one attribute, no
///    overwrite), this one the claim itself, so a spawn never touches. The lifetime is counted from
///    the claim too (`Worker::spawned_at`, set by it), by our own clock and not by a launch time the
///    platform reports: a machine's age and its token's are one clock, and a start can't reset it.
/// 3. **Mint its token.** `worker_token_issuer().issue(&id, generation, worker.maximum_lifetime())`:
///    `exp` is the machine's lifetime from the claim, so the token and the reaper's age of the machine
///    end at about the same moment (the minting is a moment after `spawned_at`). `generation` is what keeps the token of a machine that is
///    gone from opening this slot's next one (`Worker::accepts`).
/// 4. **Hand both to the control plane.** `SpawnRequest` gains the token and the worker id (and the
///    `Market` for `spot`); plap-ec2 owns the user-data text, builds it from the token (see
///    `todos/feats/workers-are-slots.md`, "EC2 bootstrap") and tags the instance with the id, which is how
///    the reaper maps a machine back to its slot (`ComputeInstance::owner`). The api sends the token
///    and the id, never a script. user-data is
///    readable from the instance and the console, which is accepted because the token is scoped to
///    workers and one generation of one slot, and short-lived.
///    **The market.** The payload's `Market` (default `PreferSpot`) replaces `spot: bool`. For
///    `PreferSpot` the launch is tried as spot, and only on `DomainError::NoCapacity` again as
///    on-demand, with the same token and the same slot: the market belongs to the machine, not to
///    the slot. Any other error is the spawn's failure and does not fall back. If on-demand has no
///    capacity either, the spawn is `NoCapacity` and the slot is given back. The response says
///    which market the machine got (`ComputeInstance::is_spot` already does). plap-ec2 has to
///    report EC2's capacity errors as `NoCapacity` and nothing else, or the fallback can't tell
///    them from a bug.
/// 5. **Say it launched.** After the control plane accepts it,
///    `worker().transition(id, generation, Starting, Active, now)`. `false` is no error (the reaper
///    got to it first and it is theirs to say).
/// 6. **Answer as before.** The response stays `ComputeDTO` and says nothing of the worker or its
///    token: the caller sees the machine, and the token goes only to the machine.
///
/// Failure policy, step by step. A failed claim or mint stops the spawn with nothing launched (a
/// mint that fails after a claim gives the slot back: `transition(.., Starting, Terminated, ..)`).
/// A failed launch gives the slot back the same way. If that write fails too, or the api dies
/// between 1 and 5, the slot is left `Starting` and the reaper sets it right within a run: `Active`
/// if the machine is there, `Terminated` if it is not by the end of the grace. A spawn never needs
/// to be undone by hand. The firewall change for the caller's address is still the control
/// plane's, as today.
///
/// The token is a secret: it must never be logged, nor be in an error, nor in a type that derives
/// `Debug` as it is. `JWT` derives `Debug` today, so it prints in full, and `SpawnRequest` does too:
/// either `SpawnRequest` holds it behind a redacting wrapper, or the field is left out of its `Debug`.
///
/// Dash is spawned by its own usecase with its own payload (not `SpawnRequest`, which is EC2's),
/// and does steps 1 to 3 and 5 the same way: they belong in one shared function, not in two copies.
///
/// Needs: `HasWorker` in `SpawnRepos`, `HasWorkerTokenIssuer` in `SpawnClients`, and a `now`.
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
        // spec step 1 goes here, after the checks that can refuse and before anything that costs:
        // worker().claim(Platform::Ec2, now)
        let preset = self.clients.gpu_preset();
        if preset.image_id.is_none() && preset.launch_template.is_none() {
            return Err(DomainError::Prerequisite(
                "no GPU launch template or image is set up".into(),
            ));
        }
        // spec step 3 goes here: issue the token, for the claimed generation and the worker's own
        // maximum_lifetime()
        let request = SpawnRequest {
            image_id: preset.image_id.clone(),
            instance_type: self.payload.instance_type.clone(),
            launch_template: preset.launch_template.clone(),
            spot: self.payload.spot,
            ip: Some(ip),
            // spec step 4: + the token and the worker id
        };
        // spec step 5 goes here: transition Starting -> Active; on a failed launch, back to Terminated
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

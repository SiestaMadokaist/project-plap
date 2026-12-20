use domain::{
    commands::compute::ComputeInstanceID,
    errors::DomainError,
    worker::{ActiveWorker, Platform, WorkerId, WorkerInstanceId},
};

use crate::application::ports::clients::{compute::ComputeClient, worker_platform::WorkerPlatform};

/// EC2, over plap-ec2. Narrower than `ComputeClient` on purpose.
///
/// What is *active* (what bills) is decided here, in EC2's words: anything but `terminated`, for
/// on-demand and spot alike. A stopped one is active: it keeps its disk, which bills, and its
/// slot, and the reaper ends it when its lifetime is up. `shutting-down` is active too, so its
/// slot is not freed until it is really gone. One rule and no special case is the point: whatever
/// is not gone is paid for, so it is the reaper's to end, never ours to guess is free.
///
/// It lists with `ComputeClient::list_all`, which includes what the control plane did not launch:
/// a machine nobody tagged still bills, so it must never be invisible. It has no `owner`, which
/// makes it a stray (told to Discord on every run, never ended).
///
/// `owner` (the tag set at spawn) is the worker. `stopped` and `stopping` are *paused*: the
/// machine is taking a break, and the reaper ends it only for its age. EC2's launch time is not
/// used at all: the age of a machine is its slot's `spawned_at`.
pub struct Ec2Platform<C: ComputeClient> {
    client: C,
}

impl<C: ComputeClient> Ec2Platform<C> {
    pub fn new(client: C) -> Self {
        Self { client }
    }
}

impl<C: ComputeClient> WorkerPlatform for Ec2Platform<C> {
    fn platform(&self) -> Platform {
        Platform::Ec2
    }

    async fn active(&self) -> Result<Vec<ActiveWorker>, DomainError> {
        let listed = self.client.list_all().await?;
        Ok(listed
            .into_iter()
            .filter(|i| i.status != "terminated")
            .map(|i| ActiveWorker {
                platform: Platform::Ec2,
                instance: WorkerInstanceId(i.id.0),
                paused: matches!(i.status.as_str(), "stopping" | "stopped"),
                worker: i.owner.map(WorkerId),
            })
            .collect())
    }

    async fn terminate(&self, id: &WorkerInstanceId) -> Result<(), DomainError> {
        match self
            .client
            .terminate(&ComputeInstanceID(id.0.clone()))
            .await
        {
            Ok(_) => Ok(()),
            // the control plane answers an id it doesn't know with a ValidationError
            Err(DomainError::ValidationError(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use domain::commands::compute::{ComputeInstance, ComputeInstanceID};

    use super::*;
    use crate::application::ports::clients::compute::MockComputeClient;

    fn instance(id: &str, status: &str, spot: bool, owner: Option<&str>) -> ComputeInstance {
        ComputeInstance {
            ip: None,
            id: ComputeInstanceID(id.into()),
            is_spot: spot,
            status: status.into(),
            tipe: "g6.xlarge".into(),
            owner: owner.map(str::to_string),
        }
    }

    fn platform(listed: Vec<ComputeInstance>) -> Ec2Platform<MockComputeClient> {
        let mut client = MockComputeClient::new();
        client
            .expect_list_all()
            .returning(move || Ok(listed.clone()));
        Ec2Platform::new(client)
    }

    /// the ids of what `active` keeps, of instances in each `status`
    async fn active_of(spot: bool, statuses: &[&str]) -> Vec<String> {
        let listed = statuses
            .iter()
            .map(|s| instance(s, s, spot, Some("w1")))
            .collect();
        platform(listed)
            .active()
            .await
            .unwrap()
            .into_iter()
            .map(|a| a.instance.0)
            .collect()
    }

    #[test]
    fn it_is_ec2() {
        assert_eq!(platform(vec![]).platform(), Platform::Ec2);
    }

    const STATES: [&str; 6] = [
        "pending",
        "running",
        "stopping",
        "stopped",
        "shutting-down",
        "terminated",
    ];

    #[tokio::test]
    async fn a_machine_is_active_in_every_state_but_terminated() {
        let kept = active_of(false, &STATES).await;
        assert_eq!(
            kept,
            ["pending", "running", "stopping", "stopped", "shutting-down"]
        );
    }

    /// a stopped spot machine still bills its disk: it is the reaper's to end, like any other
    #[tokio::test]
    async fn spot_is_no_different_from_on_demand() {
        assert_eq!(
            active_of(true, &STATES).await,
            active_of(false, &STATES).await
        );
        assert!(active_of(true, &["stopped"]).await == ["stopped"]);
    }

    #[tokio::test]
    async fn a_state_not_known_is_taken_as_billing() {
        // better a slot held than one freed under a machine that lives
        assert_eq!(
            active_of(false, &["something-new"]).await,
            ["something-new"]
        );
        assert_eq!(active_of(true, &["something-new"]).await, ["something-new"]);
    }

    #[tokio::test]
    async fn the_worker_is_the_owner_tag() {
        let p = platform(vec![instance("i-1", "running", false, Some("w1"))]);
        let got = p.active().await.unwrap();
        assert_eq!(got[0].platform, Platform::Ec2);
        assert_eq!(got[0].worker, Some(domain::worker::WorkerId("w1".into())));
    }

    #[tokio::test]
    async fn a_machine_with_no_owner_tag_is_listed_as_nobodys() {
        // an untagged one is not hidden: it is a stray, and a stray is told about, never ended
        let p = platform(vec![instance("i-1", "running", false, None)]);
        assert_eq!(p.active().await.unwrap()[0].worker, None);
    }

    /// stopped or on its way to it is a break, spot or not; every other state is up
    #[tokio::test]
    async fn a_stopped_machine_is_paused_and_the_others_are_not() {
        for spot in [false, true] {
            let listed = ["pending", "running", "stopping", "stopped", "shutting-down"]
                .iter()
                .map(|s| instance(s, s, spot, Some("w1")))
                .collect();
            let got = platform(listed).active().await.unwrap();
            let paused: Vec<_> = got
                .iter()
                .map(|a| (a.instance.0.as_str(), a.paused))
                .collect();
            assert_eq!(
                paused,
                [
                    ("pending", false),
                    ("running", false),
                    ("stopping", true),
                    ("stopped", true),
                    ("shutting-down", false)
                ]
            );
        }
    }

    #[tokio::test]
    async fn a_listing_that_failed_is_an_error_and_not_a_shorter_list() {
        let mut client = MockComputeClient::new();
        client
            .expect_list_all()
            .returning(|| Err(DomainError::Disconnected("plap-ec2 is down".into())));
        assert!(Ec2Platform::new(client).active().await.is_err());
    }

    #[tokio::test]
    async fn terminating_goes_to_the_control_plane() {
        let mut client = MockComputeClient::new();
        client
            .expect_terminate()
            .times(1)
            .withf(|id| id.0 == "i-1")
            .returning(|_| Ok(instance("i-1", "shutting-down", false, None)));
        Ec2Platform::new(client)
            .terminate(&WorkerInstanceId("i-1".into()))
            .await
            .unwrap();
    }

    /// the control plane answers an id it doesn't know with a ValidationError (see ComputeClient)
    #[tokio::test]
    async fn terminating_what_is_already_gone_is_fine() {
        let mut client = MockComputeClient::new();
        client
            .expect_terminate()
            .returning(|_| Err(DomainError::ValidationError("unknown instance".into())));
        Ec2Platform::new(client)
            .terminate(&WorkerInstanceId("i-gone".into()))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn any_other_failure_to_terminate_is_an_error() {
        let mut client = MockComputeClient::new();
        client
            .expect_terminate()
            .returning(|_| Err(DomainError::Disconnected("plap-ec2 is down".into())));
        let result = Ec2Platform::new(client)
            .terminate(&WorkerInstanceId("i-1".into()))
            .await;
        assert!(result.is_err());
    }
}

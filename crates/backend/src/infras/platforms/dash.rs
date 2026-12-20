use domain::{
    errors::DomainError,
    worker::{ActiveWorker, Platform, WorkerInstanceId},
};

use crate::application::ports::clients::{dash::DashClient, worker_platform::WorkerPlatform};

/// dash. Active is anything but terminated. `active` maps a `DashInstance` to an `ActiveWorker`:
/// one dash can't name the owner of is nobody's (an orphan). Whether dash can pause an instance is
/// not known: until it is, nothing is `paused`, and the reaper takes every machine as up.
pub struct DashPlatform<C: DashClient> {
    #[allow(dead_code)] // skeleton: nothing reads it until the impl is written
    client: C,
}

impl<C: DashClient> DashPlatform<C> {
    pub fn new(_client: C) -> Self {
        todo!("platforms: wrap the dash client")
    }
}

impl<C: DashClient> WorkerPlatform for DashPlatform<C> {
    fn platform(&self) -> Platform {
        todo!("platforms: Platform::Dash")
    }

    async fn active(&self) -> Result<Vec<ActiveWorker>, DomainError> {
        todo!("platforms: client.list, keep the active ones, map DashInstance to ActiveWorker")
    }

    async fn terminate(&self, _id: &WorkerInstanceId) -> Result<(), DomainError> {
        todo!("platforms: client.terminate, an instance already gone is Ok")
    }
}

#[cfg(test)]
mod tests {
    use domain::commands::dash::{DashInstance, DashInstanceId};

    use super::*;
    use crate::application::ports::clients::dash::MockDashClient;

    fn instance(id: &str, owner: Option<&str>, status: &str) -> DashInstance {
        DashInstance {
            id: DashInstanceId(id.into()),
            owner: owner.map(str::to_string),
            status: status.into(),
        }
    }

    fn platform(listed: Vec<DashInstance>) -> DashPlatform<MockDashClient> {
        let mut client = MockDashClient::new();
        client.expect_list().returning(move || Ok(listed.clone()));
        DashPlatform::new(client)
    }

    #[test]
    #[ignore = "dash: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    fn it_is_dash() {
        assert_eq!(platform(vec![]).platform(), Platform::Dash);
    }

    #[tokio::test]
    #[ignore = "dash: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    async fn dashs_instance_becomes_an_active_worker() {
        let got = platform(vec![instance("d-1", Some("w1"), "running")])
            .active()
            .await
            .unwrap();
        assert_eq!(got[0].platform, Platform::Dash);
        assert_eq!(got[0].instance.0, "d-1");
        assert!(!got[0].paused);
        assert_eq!(got[0].worker, Some(domain::worker::WorkerId("w1".into())));
    }

    #[tokio::test]
    #[ignore = "dash: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    async fn dash_is_active_unless_it_is_terminated() {
        let got = platform(vec![
            instance("d-1", Some("w1"), "running"),
            instance("d-2", Some("w2"), "paused"),
            instance("d-3", Some("w3"), "terminated"),
        ])
        .active()
        .await
        .unwrap();
        let ids: Vec<_> = got.iter().map(|a| a.instance.0.as_str()).collect();
        assert_eq!(ids, ["d-1", "d-2"]);
    }

    #[tokio::test]
    #[ignore = "dash: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    async fn an_instance_dash_cannot_name_the_owner_of_is_nobodys() {
        let got = platform(vec![instance("d-1", None, "running")])
            .active()
            .await
            .unwrap();
        assert_eq!(got[0].worker, None);
    }

    #[tokio::test]
    #[ignore = "dash: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    async fn a_listing_that_failed_is_an_error_and_not_a_shorter_list() {
        let mut client = MockDashClient::new();
        client
            .expect_list()
            .returning(|| Err(DomainError::Disconnected("dash is down".into())));
        assert!(DashPlatform::new(client).active().await.is_err());
    }

    #[tokio::test]
    #[ignore = "dash: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    async fn terminating_goes_to_dash() {
        let mut client = MockDashClient::new();
        client
            .expect_terminate()
            .times(1)
            .withf(|id| id.0 == "d-1")
            .returning(|_| Ok(()));
        DashPlatform::new(client)
            .terminate(&WorkerInstanceId("d-1".into()))
            .await
            .unwrap();
    }
}

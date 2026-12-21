//! dash over HTTP (`bruno/dash`). Listing and the ssh details work; creating and ending a machine
//! are not written.

use domain::{
    commands::dash::{DashInstance, DashInstanceId, DashSpawn, DashSshEndpoint},
    errors::DomainError,
    worker::{startup::is_plain_instance_id, WorkerInstanceId},
};
use pkg::types::strings::URL;
use serde::Deserialize;

use crate::application::ports::clients::dash::DashClient;

pub struct DashHttp {
    client: reqwest::Client,
    base: URL,
    api_key: String,
}

impl std::fmt::Debug for DashHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DashHttp")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl DashHttp {
    /// `api_key` is sent as `Authorization: Bearer`. It can read every machine's password: never
    /// logged.
    pub fn new(client: reqwest::Client, base: URL, api_key: String) -> Self {
        Self {
            client,
            base,
            api_key,
        }
    }

    /// for an api with no dash set up: every call is `Prerequisite`
    pub fn disabled() -> Self {
        Self::new(reqwest::Client::new(), URL(String::new()), String::new())
    }

    /// The body of a `GET`. **It is never in an error**: one of these holds a password.
    async fn get(&self, path: &str) -> Result<String, DomainError> {
        if self.api_key.is_empty() {
            return Err(DomainError::Prerequisite("dash is not set up".into()));
        }
        let unreachable =
            |e: reqwest::Error| DomainError::HttpConnectionFailed(e.without_url().to_string());
        let response = self
            .client
            .get(self.base.e(path).0)
            .bearer_auth(&self.api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(DomainError::NotFound);
        }
        if !status.is_success() {
            return Err(DomainError::ApiError(format!("dash answered {status}")));
        }
        response.text().await.map_err(unreachable)
    }
}

/// dash's list, as far as it is read
#[derive(Deserialize)]
struct Listed {
    instances: Vec<ListedInstance>,
}

#[derive(Deserialize)]
struct ListedInstance {
    id: DashInstanceId,
    state: String,
}

/// the only state seen on a machine that is up
const RUNNING: &str = "running";

fn running(body: &str) -> Result<Vec<DashInstance>, DomainError> {
    let listed: Listed = serde_json::from_str(body)
        .map_err(|_| DomainError::Serialize("dash's instance list".into()))?;
    Ok(listed
        .instances
        .into_iter()
        .filter(|i| i.state == RUNNING)
        // dash has no label to name an owner with
        .map(|i| DashInstance {
            id: i.id,
            owner: None,
            status: i.state,
        })
        .collect())
}

impl DashClient for DashHttp {
    async fn spawn(&self, _spawn: &DashSpawn) -> Result<DashInstance, DomainError> {
        todo!("dash: create a machine labelled with the owner")
    }

    async fn list(&self) -> Result<Vec<DashInstance>, DomainError> {
        running(&self.get("/instances").await?)
    }

    async fn terminate(&self, _id: &DashInstanceId) -> Result<(), DomainError> {
        todo!("dash: terminate an instance")
    }

    async fn ssh_endpoint(&self, id: &DashInstanceId) -> Result<DashSshEndpoint, DomainError> {
        // it goes into the path
        if !is_plain_instance_id(&WorkerInstanceId(id.0.clone())) {
            return Err(DomainError::ValidationError("not an instance id".into()));
        }
        let body = self.get(&format!("/instances/{}/connection", id.0)).await?;
        // what a booting machine answers has not been seen: anything unreadable counts as that
        serde_json::from_str(&body).map_err(|_| {
            DomainError::Prerequisite("still booting: dash gave no connection details yet".into())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_running_instances_are_listed() {
        let body = r#"{"instances":[{"id":"i-a","state":"running","name":"x"},{"id":"i-b","state":"stopped"}]}"#;
        let ids: Vec<_> = running(body).unwrap().into_iter().map(|i| i.id.0).collect();
        assert_eq!(ids, ["i-a"]);
    }

    #[tokio::test]
    async fn with_no_key_nothing_is_asked() {
        let result = DashHttp::disabled().list().await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }
}

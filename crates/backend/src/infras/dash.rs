//! dash over HTTP. Its API is not known yet; this is the shape the reaper needs.

use domain::{
    commands::dash::{DashInstance, DashInstanceId, DashSpawn, DashSshEndpoint},
    errors::DomainError,
};
use pkg::types::strings::URL;

use crate::application::ports::clients::dash::DashClient;

pub struct DashHttp {
    #[allow(dead_code)] // skeleton: nothing reads them until the impl is written
    client: reqwest::Client,
    #[allow(dead_code)]
    base: URL,
}

impl DashHttp {
    /// `api_key` is sent as `Authorization: Bearer`. It can read every machine's password: never
    /// logged.
    pub fn new(_client: reqwest::Client, _base: URL, _api_key: String) -> Self {
        todo!("dash: keep the client and the origin; add the credentials dash asks for")
    }
}

impl DashClient for DashHttp {
    async fn spawn(&self, _spawn: &DashSpawn) -> Result<DashInstance, DomainError> {
        todo!("dash: create a machine labelled with the owner")
    }

    async fn list(&self) -> Result<Vec<DashInstance>, DomainError> {
        todo!("dash: list the running instances")
    }

    async fn terminate(&self, _id: &DashInstanceId) -> Result<(), DomainError> {
        todo!("dash: terminate an instance")
    }

    async fn ssh_endpoint(&self, _id: &DashInstanceId) -> Result<DashSshEndpoint, DomainError> {
        todo!(
            "dash: the ssh endpoint of one instance; its password never goes to a log or an error"
        )
    }
}

//! dash over HTTP (`bruno/dash`): listing machines, and the ssh details of one.

use domain::{
    commands::dash::{DashInstance, DashInstanceId, DashSshEndpoint},
    errors::DomainError,
    worker::{startup::is_plain_instance_id, WorkerInstanceId},
};
use pkg::types::strings::URL;
use serde::Deserialize;
use serde_json::Value;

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

/// Only `id` and `state` are needed. The rest is shown to the owner, and **its types have not
/// been seen**, so it is taken as whatever it is.
#[derive(Deserialize)]
struct ListedInstance {
    id: DashInstanceId,
    state: String,
    #[serde(default)]
    name: Value,
    #[serde(default)]
    display_name: Value,
    #[serde(default)]
    product_id: Value,
    #[serde(default)]
    hourly_cents: Value,
}

/// `GET /products`, as far as it is read: how an instance's `product_id` is told
#[derive(Deserialize)]
struct Catalog {
    data: Vec<Product>,
}

#[derive(Deserialize)]
struct Product {
    #[serde(default)]
    id: Value,
    #[serde(default)]
    name: Value,
    #[serde(default, rename = "billingType")]
    billing_type: Value,
    #[serde(default, rename = "gpuCount")]
    gpu_count: Value,
    #[serde(default, rename = "vramGb")]
    vram_gb: Value,
}

/// a word dash gave, if it is one and not empty
fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// an id as text, whether dash writes it as a number or a string
fn id_text(value: &Value) -> Option<String> {
    value
        .as_u64()
        .map(|n| n.to_string())
        .or_else(|| text(value))
}

fn count(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// Nothing, if dash's answer can't be read: the machines are then listed without details.
fn catalog(body: &str) -> Vec<Product> {
    serde_json::from_str::<Catalog>(body).map_or_else(|_| Vec::new(), |c| c.data)
}

/// the only state seen on a machine that is up
const RUNNING: &str = "running";

fn running(body: &str, products: &[Product]) -> Result<Vec<DashInstance>, DomainError> {
    let listed: Listed = serde_json::from_str(body)
        .map_err(|_| DomainError::Serialize("dash's instance list".into()))?;
    Ok(listed
        .instances
        .into_iter()
        .filter(|i| i.state == RUNNING)
        // dash has no label to name an owner with
        .map(|i| {
            let product = id_text(&i.product_id).and_then(|id| {
                products
                    .iter()
                    .find(|p| id_text(&p.id).as_ref() == Some(&id))
            });
            DashInstance {
                name: text(&i.display_name).or_else(|| text(&i.name)),
                product: product.and_then(|p| text(&p.name)),
                billing: product.and_then(|p| text(&p.billing_type)),
                gpu_count: product.and_then(|p| count(&p.gpu_count)),
                vram_gb: product.and_then(|p| count(&p.vram_gb)),
                hourly_cents: i.hourly_cents.as_u64(),
                id: i.id,
                owner: None,
                status: i.state,
            }
        })
        .collect())
}

impl DashClient for DashHttp {
    async fn list(&self) -> Result<Vec<DashInstance>, DomainError> {
        let instances = self.get("/instances").await?;
        // the details are a help, not a need: without them the machines are still listed
        let products = match self.get("/products").await {
            Ok(body) => catalog(&body),
            Err(e) => {
                tracing::warn!("dash's products could not be read: {e}");
                Vec::new()
            }
        };
        running(&instances, &products)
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
        let ids: Vec<_> = running(body, &[])
            .unwrap()
            .into_iter()
            .map(|i| i.id.0)
            .collect();
        assert_eq!(ids, ["i-a"]);
    }

    #[test]
    fn an_instance_is_told_by_its_product_whatever_the_ids_are_written_as() {
        let body = r#"{"instances":[{"id":"i-a","state":"running","name":"pod","display_name":"",
            "product_id":7,"hourly_cents":55}]}"#;
        let products = catalog(
            r#"{"success":true,"data":[{"id":"7","name":"RTX 4090","billingType":"dynamic",
                "gpuCount":1,"vramGb":24}]}"#,
        );
        let found = running(body, &products).unwrap().remove(0);
        assert_eq!(found.name.as_deref(), Some("pod"));
        assert_eq!(found.product.as_deref(), Some("RTX 4090"));
        assert_eq!(found.billing.as_deref(), Some("dynamic"));
        assert_eq!((found.gpu_count, found.vram_gb), (Some(1), Some(24)));
        assert_eq!(found.hourly_cents, Some(55));
    }

    #[test]
    fn a_machine_is_listed_when_nothing_is_known_about_it() {
        let body = r#"{"instances":[{"id":"i-a","state":"running","product_id":"gone"}]}"#;
        let found = running(body, &catalog("not json")).unwrap().remove(0);
        assert!(found.product.is_none() && found.name.is_none());
    }

    #[tokio::test]
    async fn with_no_key_nothing_is_asked() {
        let result = DashHttp::disabled().list().await;
        assert!(matches!(result, Err(DomainError::Prerequisite(_))));
    }
}

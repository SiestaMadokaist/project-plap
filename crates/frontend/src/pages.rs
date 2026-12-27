pub mod controls;
pub mod login;
pub mod models;
pub mod ollama;
pub mod outputs;
pub mod templates;

/// An API client for the host at `url`.
fn plap_at(jwt: &pkg::auth::claims::JWT, url: &str) -> crate::api::plap::PlapApi {
    use crate::env::ENV;
    use domain::storage::StorageBucket;

    crate::api::plap::PlapApi::new(
        jwt.clone(),
        pkg::types::strings::URL(url.to_string()),
        StorageBucket(ENV.model_bucket.to_string()),
        StorageBucket(ENV.io_bucket.to_string()),
    )
}

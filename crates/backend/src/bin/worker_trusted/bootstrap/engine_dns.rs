//! Points the engine's DNS name at this machine, so that it can be reached without looking up its
//! address. plap-ec2 owns the record (which name it is, is its setting) and does the change: this
//! only tells it our public address, signed with the worker's wallet.

use std::{net::Ipv4Addr, time::Duration};

use anyhow::Context;
use backend::{
    application::ports::clients::compute::ComputeClient,
    infras::{authorizer::ecdsa::PrivKey, ec2::PlapEc2},
};

use crate::env::RemoteEnv;

/// where an EC2 instance asks about itself (IMDSv2)
const METADATA: &str = "http://169.254.169.254";
const ATTEMPTS: u32 = 12;
const PAUSE: Duration = Duration::from_secs(10);

/// Never fails the worker: the name is a convenience, and the queue runs without it.
pub async fn point_at_this_box(env: &RemoteEnv) {
    for attempt in 1..=ATTEMPTS {
        match point(env).await {
            Ok(ip) => return tracing::info!("the engine's DNS name points at {ip}"),
            Err(e) => tracing::warn!("could not set the DNS name ({attempt}/{ATTEMPTS}): {e:#}"),
        }
        if attempt < ATTEMPTS {
            tokio::time::sleep(PAUSE).await;
        }
    }
}

async fn point(env: &RemoteEnv) -> anyhow::Result<Ipv4Addr> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()?;
    let ip = public_ipv4(METADATA).await?;
    let key = PrivKey::new(&env.wallet_privkey)?;
    let address = key.pubkey().address()?;
    let compute = PlapEc2::new(http, &env.ec2_url, &env.wallet_privkey, &address)?;
    compute.dns_set(ip).await?;
    Ok(ip)
}

/// this instance's public address, as its metadata service tells it
async fn public_ipv4(base: &str) -> anyhow::Result<Ipv4Addr> {
    // never through a proxy: the address is the machine's own link
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()?;
    let token = http
        .put(format!("{base}/latest/api/token"))
        .header("x-aws-ec2-metadata-token-ttl-seconds", "60")
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let text = http
        .get(format!("{base}/latest/meta-data/public-ipv4"))
        .header("x-aws-ec2-metadata-token", token)
        .send()
        .await?
        .error_for_status()
        .context("this instance has no public IPv4")?
        .text()
        .await?;
    Ok(text.trim().parse()?)
}

#[cfg(test)]
mod tests {
    use axum::{
        http::{HeaderMap, StatusCode},
        routing::{get, put},
        Router,
    };

    use super::*;

    async fn metadata(ip: &'static str) -> String {
        let app = Router::new()
            .route("/latest/api/token", put(|| async { "t0k3n" }))
            .route(
                "/latest/meta-data/public-ipv4",
                get(move |headers: HeaderMap| async move {
                    match headers.get("x-aws-ec2-metadata-token") {
                        Some(token) if token == "t0k3n" => (StatusCode::OK, ip),
                        _ => (StatusCode::UNAUTHORIZED, ""),
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn asks_the_metadata_service_with_a_token() {
        let base = metadata("203.0.113.7\n").await;
        let ip = public_ipv4(&base).await.unwrap();
        assert_eq!(ip, Ipv4Addr::new(203, 0, 113, 7));
    }

    #[tokio::test]
    async fn what_is_not_an_address_is_refused() {
        let base = metadata("<html>").await;
        assert!(public_ipv4(&base).await.is_err());
    }
}

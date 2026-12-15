//! Says on Discord when ComfyUI on this box is up, so nobody has to keep looking.

use std::time::Duration;

use backend::{
    application::ports::clients::notification::NotificationClient,
    infras::notifications::discord::Discord,
};

use crate::env::{DiscordEnv, RemoteEnv};

const MESSAGE: &str = "ComfyUI is ready.";

/// Looks every `env.ready_poll` until ComfyUI answers at each of `hosts`, then says so, once per
/// start of the worker. Never fails it: the queue runs without the message.
pub async fn announce_when_ready(env: &RemoteEnv, hosts: &[&str]) {
    let Some(DiscordEnv {
        username,
        webhook_url,
    }) = &env.discord
    else {
        return tracing::info!("DISCORD_WEBHOOK_URL is not set: nobody is told when it's ready");
    };
    let discord = Discord::new(
        reqwest::Client::new(),
        username.clone(),
        webhook_url.clone(),
    );
    announce(&discord, hosts, env.ready_poll).await;
}

/// a message that could not be sent is tried again after the next look
async fn announce<N: NotificationClient>(to: &N, hosts: &[&str], every: Duration) {
    // a box that does both has the same address twice
    let mut hosts = hosts.to_vec();
    hosts.sort_unstable();
    hosts.dedup();
    loop {
        if all_up(&hosts).await {
            match to.notify(MESSAGE).await {
                Ok(()) => return tracing::info!("said that ComfyUI is ready"),
                Err(e) => tracing::warn!("could not say that ComfyUI is ready: {e}"),
            }
        }
        tokio::time::sleep(every).await;
    }
}

async fn all_up(hosts: &[&str]) -> bool {
    for host in hosts {
        if !is_up(host).await {
            return false;
        }
    }
    true
}

async fn is_up(comfyui: &str) -> bool {
    let request = reqwest::Client::new()
        .get(format!("{}/system_stats", comfyui.trim_end_matches('/')))
        .timeout(Duration::from_secs(5));
    matches!(request.send().await, Ok(r) if r.status().is_success())
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    use axum::{http::StatusCode, routing::get, Router};
    use domain::errors::DomainError;

    use super::*;

    /// fails the first `failures` messages
    struct Fake {
        failures: usize,
        sent: AtomicUsize,
    }

    impl NotificationClient for Fake {
        async fn notify(&self, _: &str) -> Result<(), DomainError> {
            if self.sent.fetch_add(1, Ordering::SeqCst) < self.failures {
                return Err(DomainError::HttpError("discord is down".into()));
            }
            Ok(())
        }
    }

    /// a ComfyUI that answers 503 to the first `starting` looks
    async fn comfyui(starting: usize) -> (String, Arc<AtomicUsize>) {
        let looks = Arc::new(AtomicUsize::new(0));
        let seen = looks.clone();
        let app = Router::new().route(
            "/system_stats",
            get(move || async move {
                if seen.fetch_add(1, Ordering::SeqCst) < starting {
                    StatusCode::SERVICE_UNAVAILABLE
                } else {
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, looks)
    }

    #[tokio::test]
    async fn waits_until_comfyui_answers_then_says_so_once() {
        let (base, looks) = comfyui(2).await;
        let to = Fake {
            failures: 0,
            sent: AtomicUsize::new(0),
        };
        announce(&to, &[&base], Duration::from_millis(5)).await;
        assert_eq!(looks.load(Ordering::SeqCst), 3);
        assert_eq!(to.sent.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_message_that_could_not_be_sent_is_tried_again() {
        let (base, _) = comfyui(0).await;
        let to = Fake {
            failures: 1,
            sent: AtomicUsize::new(0),
        };
        announce(&to, &[&base], Duration::from_millis(5)).await;
        assert_eq!(to.sent.load(Ordering::SeqCst), 2);
    }
}

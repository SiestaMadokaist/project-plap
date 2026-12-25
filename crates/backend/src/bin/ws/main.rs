//! API Gateway's websocket: joins connections to their user's room (a worker's to the workers'),
//! and removes them again.
//! Nothing a client sends is acted on; the pushing is done by the api.

use backend::application::usecases::ws::{
    connect::ConnectSvc, connect_worker::ConnectWorkerSvc, disconnect::DisconnectSvc,
};
use domain::{errors::DomainError, ws::ConnectionId};
use dto::resources::ws::WS_PROTOCOL;
use lambda_runtime::{run, service_fn, Error, LambdaEvent};
use pkg::{auth::claims::JWT, types::time::Timestamp};
use serde_json::{json, Value};

mod bootstrap;
mod env;

use bootstrap::{client::WsClients, repo::WsRepos};
use env::WsEnv;

/// The token the client offered after our protocol name, in `Sec-WebSocket-Protocol`.
fn offered_token(event: &Value) -> Option<JWT> {
    let (_, offered) = event["headers"]
        .as_object()?
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("sec-websocket-protocol"))?;
    let mut parts = offered.as_str()?.split(',').map(str::trim);
    if parts.next()? != WS_PROTOCOL {
        return None;
    }
    parts
        .next()
        .filter(|token| !token.is_empty())
        .map(|token| JWT(token.to_string()))
}

fn status(code: u16) -> Value {
    json!({ "statusCode": code })
}

async fn handle(repos: &WsRepos, clients: &WsClients, event: Value) -> Result<Value, DomainError> {
    // the event holds the token on `$connect`: never log it whole
    let route = event["requestContext"]["routeKey"].as_str();
    let id = event["requestContext"]["connectionId"].as_str();
    let (Some(route), Some(id)) = (route, id) else {
        return Ok(status(400));
    };
    let id = ConnectionId(id.to_string());
    tracing::info!(route, connection_id = %id, "websocket event");
    match route {
        "$connect" => {
            let Some(token) = offered_token(&event) else {
                return Ok(status(401));
            };
            let now = Timestamp::now();
            let user = ConnectSvc::new(repos, clients, id.clone(), token.clone(), now);
            let joined = match user.exec().await {
                // not a user's token: it may be a worker's
                Err(DomainError::NotAllowed(_)) => {
                    ConnectWorkerSvc::new(repos, clients, id, token, now)
                        .exec()
                        .await
                }
                other => other,
            };
            match joined {
                // the browser drops the connection unless a protocol it offered is chosen
                Ok(()) => Ok(json!({
                    "statusCode": 200,
                    "headers": { "Sec-WebSocket-Protocol": WS_PROTOCOL }
                })),
                Err(DomainError::NotAllowed(why)) => {
                    tracing::info!("refused: {why}");
                    Ok(status(401))
                }
                Err(e) => Err(e),
            }
        }
        "$disconnect" => {
            DisconnectSvc::new(repos, id).exec().await?;
            Ok(status(200))
        }
        _ => Ok(status(200)),
    }
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    backend::init_env();
    let env = WsEnv::from_env();
    let _sentry = backend::init_sentry(env.sentry_dsn.as_deref(), &env.sentry_env);
    backend::init_tracing();
    if env.sanity_run() {
        return Ok(());
    }
    let config = aws_config::from_env().load().await;
    let repos = WsRepos::new(&env, &config);
    let clients = WsClients::new(&env);
    let (repos, clients) = (&repos, &clients);
    run(service_fn(move |event: LambdaEvent<Value>| async move {
        handle(repos, clients, event.payload)
            .await
            .map_err(Error::from)
    }))
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(header: &str, value: &str) -> Option<String> {
        offered_token(&json!({ "headers": { header: value } })).map(|t| t.0)
    }

    #[test]
    fn the_token_follows_our_protocol() {
        let name = "Sec-WebSocket-Protocol";
        assert_eq!(token(name, "plap.v1, a.b.c"), Some("a.b.c".into()));
        assert_eq!(
            token("sec-websocket-protocol", "plap.v1,a.b.c"),
            Some("a.b.c".into())
        );
        for bad in ["plap.v1", "plap.v1, ", "a.b.c", "other, a.b.c", ""] {
            assert_eq!(token(name, bad), None, "{bad:?}");
        }
        assert!(offered_token(&json!({})).is_none());
    }
}

use std::{net::IpAddr, sync::Arc};

use axum::{
    body::Bytes,
    extract::{FromRequest, FromRequestParts, Request},
    http::request::Parts,
    response::{IntoResponse, Response},
};
use domain::{ctx, errors::DomainError};
use dto::response::{ToResp, DTO};

use super::resp::{no, yes, ServerResponse};
use crate::bootstrap::{client::ApiClients, repo::ApiRepos};

/// Shared by every handler; cloning is cheap since it is all `Arc`.
#[derive(Clone)]
pub struct AppState {
    pub repos: Arc<ApiRepos>,
    pub clients: Arc<ApiClients<'static, ()>>,
}

/// What every handler returns.
pub type Reply = Result<ServerResponse, ApiError>;

/// `DomainError` lives in another crate, so it can't implement axum's `IntoResponse`
/// here (orphan rule). This local wrapper can, and `From` lets handlers use `?`.
pub struct ApiError(pub DomainError);

impl From<DomainError> for ApiError {
    fn from(e: DomainError) -> Self {
        ApiError(e)
    }
}

/// `payload.try_into()?` fails with a serde error; go through `DomainError`'s own conversion.
impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> Self {
        ApiError(DomainError::from(e))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        tracing::error!("unhandled exception: {}", self.0);
        no(self.0).into_response()
    }
}

/// Turns a usecase result into the JSON envelope (`success`/`failure` + http code).
pub fn reply<D: DTO>(result: Result<D, DomainError>) -> Reply {
    result.to_result().and_then(yes).map_err(ApiError)
}

/// The `Context` the auth/guest middleware stored for this request.
pub struct Ctx(pub ctx::Context);

impl<S: Send + Sync> FromRequestParts<S> for Ctx {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        parts
            .extensions
            .get::<ctx::Context>()
            .cloned()
            .map(Ctx)
            .ok_or(ApiError(DomainError::Unhandled))
    }
}

/// Where the request came from, for the firewall rules that let a person in. `None` when it can't
/// be told, and what asks for it then refuses: a guess here would open the firewall to a stranger.
///
/// Behind API Gateway it is the `sourceIp` of the request context, which the caller can't set.
/// Without it (a proxy of ours in front, a local run) it is the last address of `X-Forwarded-For`:
/// the one our own proxy appended, not the ones the client wrote in front of it. With a CDN
/// in front that appends its own, the last one would be the CDN's: change this then.
pub struct ClientIp(pub Option<IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        let gateway = match parts
            .extensions
            .get::<lambda_http::request::RequestContext>()
        {
            Some(lambda_http::request::RequestContext::ApiGatewayV2(c)) => {
                c.http.source_ip.as_deref()
            }
            _ => None,
        };
        let forwarded = parts
            .headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok());
        Ok(ClientIp(client_ip(gateway, forwarded)))
    }
}

/// `source_ip` is the gateway's, `forwarded` the `X-Forwarded-For` header: the first wins, and
/// of the header only its last address counts.
fn client_ip(source_ip: Option<&str>, forwarded: Option<&str>) -> Option<IpAddr> {
    let last = forwarded.and_then(|v| v.rsplit(',').next());
    source_ip
        .or(last)
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
}

#[cfg(test)]
mod tests {
    use super::client_ip;

    fn ip(s: &str) -> Option<std::net::IpAddr> {
        Some(s.parse().unwrap())
    }

    #[test]
    fn the_gateways_address_wins_over_whatever_the_client_wrote() {
        assert_eq!(
            client_ip(Some("203.0.113.7"), Some("198.51.100.1")),
            ip("203.0.113.7")
        );
        assert_eq!(client_ip(Some("2001:db8::7"), None), ip("2001:db8::7"));
    }

    #[test]
    fn of_the_header_only_the_last_address_is_ours_the_ones_before_it_are_the_clients() {
        // a client that writes its own: the proxy appended the real one at the end
        assert_eq!(
            client_ip(None, Some("10.0.0.1, 198.51.100.1, 203.0.113.7")),
            ip("203.0.113.7")
        );
        assert_eq!(client_ip(None, Some("203.0.113.7")), ip("203.0.113.7"));
        assert_eq!(
            client_ip(None, Some("1.1.1.1,  2001:db8::7 ")),
            ip("2001:db8::7")
        );
    }

    #[test]
    fn an_address_that_cannot_be_read_is_none_never_a_guess() {
        for header in [
            "",
            "unknown",
            "203.0.113.7, unknown",
            "203.0.113.7:8080",
            "a,b,",
        ] {
            assert_eq!(client_ip(None, Some(header)), None, "{header:?}");
        }
        assert_eq!(client_ip(None, None), None);
        // a gateway address that isn't one does not fall back to the header
        assert_eq!(client_ip(Some("nonsense"), Some("203.0.113.7")), None);
    }
}

/// Request body as JSON. An absent or empty body is treated as `{}`, so the
/// usecases' `payload.try_into()?` sees the same thing it did behind API Gateway.
pub struct Payload(pub serde_json::Value);

impl<S: Send + Sync> FromRequest<S> for Payload {
    type Rejection = ApiError;
    async fn from_request(req: Request, state: &S) -> Result<Self, ApiError> {
        let bytes = Bytes::from_request(req, state)
            .await
            .map_err(|e| ApiError(DomainError::Serialize(e.to_string())))?;
        if bytes.is_empty() {
            return Ok(Payload(serde_json::json!({})));
        }
        serde_json::from_slice(&bytes)
            .map(Payload)
            .map_err(|e| ApiError(DomainError::Serialize(e.to_string())))
    }
}

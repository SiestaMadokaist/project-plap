use axum::{
    extract::{Request, State},
    http::HeaderMap,
    middleware::Next,
    response::{IntoResponse, Response},
};
use backend::{
    application::ports::clients::{authorizer::Authorizer, container::HasAuthValidator},
    trace_id,
};
use domain::{ctx, errors::DomainError};
use pkg::auth::claims::JWT;
use tracing::Instrument;

use super::app::{ApiError, AppState};

/// Bearer token from the `Authorization` header (optional `Bearer ` prefix).
fn token(headers: &HeaderMap) -> Result<JWT, DomainError> {
    let raw = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| DomainError::NotAllowed("missing authorization header".into()))?;
    Ok(JWT(raw
        .strip_prefix("Bearer ")
        .unwrap_or(raw)
        .trim()
        .into()))
}

/// Validates the caller, then hands the handler a ready `Context` (see `Ctx`).
pub async fn authorize(State(app): State<AppState>, req: Request, next: Next) -> Response {
    // read what we need from `req` up front: holding `&req` across the `.await` below
    // would make this future `!Send` (a request body is not `Sync`).
    let token = token(req.headers());
    let xtraceid = req.headers().get("x-trace-id");
    let trace = trace_id(xtraceid.and_then(|x| x.to_str().ok()));
    let built = async {
        let claims = app.clients.authorizer().validate(token?).await?;
        Ok::<_, DomainError>(ctx::Context::new(claims, trace))
    }
    .await;
    with_ctx(built, req, next).await
}

/// The gate of a **worker route**: a worker's token (not a user's) in the `Authorization` header,
/// checked against its slot (`usecases::agent::worker_auth::WorkerAuth`), and the handler gets
/// `Context::for_worker`. A user's token on this route is refused like any other bad one, and a
/// worker's token on a user route is refused by `authorize` (it decodes as no `AuthClaims`).
///
/// Skeleton: **not attached to any route yet**. Today `presign_attributed` is a user route and
/// stays one until `todos/feats/workers-are-slots.md` step 5 moves it, in the same change that
/// attaches this.
#[allow(dead_code)]
pub async fn authorize_worker(
    State(_app): State<AppState>,
    _req: Request,
    _next: Next,
) -> Response {
    todo!("worker gate: token(headers) -> WorkerAuth::authorize(now) -> Context::for_worker(claims, trace) -> with_ctx")
}

/// Public routes get a guest `Context`.
pub async fn guest(req: Request, next: Next) -> Response {
    let xtraceid = req.headers().get("x-trace-id");
    let trace = trace_id(xtraceid.and_then(|x| x.to_str().ok()));
    let built = Ok(ctx::Context::guest(trace));
    with_ctx(built, req, next).await
}

async fn with_ctx(
    built: Result<ctx::Context, DomainError>,
    mut req: Request,
    next: Next,
) -> Response {
    let ctx = match built {
        Ok(c) => c,
        Err(e) => return ApiError(e).into_response(),
    };
    let span = tracing::info_span!("request", trace_id = %ctx.trace_id());
    req.extensions_mut().insert(ctx);
    next.run(req).instrument(span).await
}

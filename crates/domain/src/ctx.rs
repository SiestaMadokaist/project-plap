use std::ops::Sub;

use chrono::{DateTime, Utc};
use pkg::{
    auth::claims::{AuthClaims, WorkerClaims, WorkerId},
    id::TraceId,
    types::time::MilliSecond,
};

#[derive(Debug, Clone)]
pub enum CtxAuth {
    Authorized(AuthClaims),
    /// a machine we spawned: not a user, so `auth()` is `None` for it
    Worker(WorkerClaims),
    Guest,
}

#[derive(Debug, Clone)]
pub struct Context {
    auth: CtxAuth,
    trace_id: TraceId,
    start_at: DateTime<Utc>,
}

impl Context {
    pub fn guest(trace_id: TraceId) -> Self {
        let start_at = chrono::Utc::now();
        Self {
            auth: CtxAuth::Guest,
            trace_id,
            start_at,
        }
    }
    pub fn new(auth: AuthClaims, trace_id: TraceId) -> Self {
        let start_at = chrono::Utc::now();
        Self {
            auth: CtxAuth::Authorized(auth),
            trace_id,
            start_at,
        }
    }

    /// A worker's context: only `worker()` answers in it.
    pub fn for_worker(claims: WorkerClaims, trace_id: TraceId) -> Self {
        let start_at = chrono::Utc::now();
        Self {
            auth: CtxAuth::Worker(claims),
            trace_id,
            start_at,
        }
    }

    /// the user, if it is one. A worker is not.
    pub fn auth(&self) -> Option<&AuthClaims> {
        match &self.auth {
            CtxAuth::Authorized(x) => Some(x),
            CtxAuth::Worker(_) | CtxAuth::Guest => None,
        }
    }

    /// the worker, if it is one. A user is not.
    pub fn worker(&self) -> Option<&WorkerId> {
        match &self.auth {
            CtxAuth::Worker(claims) => Some(&claims.worker),
            CtxAuth::Authorized(_) | CtxAuth::Guest => None,
        }
    }

    pub fn trace_id(&self) -> &TraceId {
        &self.trace_id
    }

    pub fn duration(&self, finished_at: DateTime<Utc>) -> MilliSecond {
        let diff = finished_at.sub(&self.start_at);
        diff.into()
    }
}

#[cfg(test)]
mod tests {
    use pkg::{auth::claims::Username, id::TraceId, types::time::Timestamp};

    use super::*;

    fn trace() -> TraceId {
        // TraceId has no constructor to reach from here without a uuid dependency
        serde_json::from_value(serde_json::json!({
            "flag": "ServerGenerated",
            "uid": "67e55044-10b1-426f-9247-bb680e5fe0c8",
        }))
        .unwrap()
    }

    fn user() -> Context {
        Context::new(
            AuthClaims {
                username: Username("alice".into()),
                sub: "0x0".into(),
                iat: Timestamp(0),
                exp: Timestamp(0),
            },
            trace(),
        )
    }

    fn worker() -> Context {
        Context::for_worker(
            WorkerClaims {
                worker: WorkerId("dash-1".into()),
                generation: Default::default(),
                iat: Timestamp(0),
                exp: Timestamp(0),
            },
            trace(),
        )
    }

    /// what keeps a worker out of every route and usecase that is for a user
    #[test]
    fn a_worker_is_not_a_user() {
        assert!(worker().auth().is_none());
    }

    #[test]
    fn a_worker_is_known_by_its_id() {
        assert_eq!(worker().worker(), Some(&WorkerId("dash-1".into())));
    }

    #[test]
    fn a_user_and_a_guest_are_not_workers() {
        assert!(user().worker().is_none());
        assert!(Context::guest(trace()).worker().is_none());
    }

    #[test]
    fn a_user_is_still_a_user() {
        assert_eq!(user().auth().unwrap().username.0, "alice");
    }
}

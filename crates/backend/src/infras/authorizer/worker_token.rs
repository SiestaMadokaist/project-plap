use domain::errors::DomainError;
use pkg::{
    auth::claims::{WorkerClaims, WorkerId, JWT},
    types::{time::Second, unit::Generation},
};

use crate::application::ports::clients::worker_token::{WorkerTokenIssuer, WorkerTokenValidator};

/// Worker tokens, HS256 under the same secret as the sessions. The two stay apart by their
/// claims (`WorkerClaims` against `AuthClaims`), so neither decodes as the other: see the tests.
pub struct WorkerJwt {
    #[allow(dead_code)] // skeleton: nothing reads it until the impl is written
    secret: String,
}

impl WorkerJwt {
    pub fn new(_secret: String) -> Self {
        todo!("worker token: keep the secret")
    }
}

impl WorkerTokenIssuer for WorkerJwt {
    fn issue(
        &self,
        _worker: &WorkerId,
        _generation: Generation,
        _lifetime: Second,
    ) -> Result<JWT, DomainError> {
        todo!("worker token: WorkerClaims for worker and generation, iat now, exp now + lifetime, HS256")
    }
}

impl WorkerTokenValidator for WorkerJwt {
    fn validate(&self, _jwt: &JWT) -> Result<WorkerClaims, DomainError> {
        todo!("worker token: decode as WorkerClaims; a failure is NotAllowed")
    }
}

#[cfg(test)]
mod tests {
    use pkg::{
        auth::claims::{AuthClaims, Username},
        types::time::Timestamp,
    };

    use super::*;
    use crate::{
        application::ports::clients::token::TokenValidator,
        infras::authorizer::{jwt, session::JwtValidator},
    };

    const SECRET: &str = "hs256-test-secret";

    fn worker() -> WorkerId {
        WorkerId("dash-1".into())
    }

    fn jwt() -> WorkerJwt {
        WorkerJwt::new(SECRET.into())
    }

    #[test]
    fn a_token_is_good_for_the_lifetime_it_was_given() {
        let token = jwt()
            .issue(&worker(), Generation(3), Second(10_800))
            .unwrap();
        let claims = jwt().validate(&token).unwrap();
        assert_eq!(claims.worker, worker());
        assert_eq!(claims.generation, Generation(3));
        assert_eq!(claims.exp.0 - claims.iat.0, 10_800);
    }

    #[test]
    fn a_token_that_ran_out_is_refused() {
        // jsonwebtoken allows 60s of leeway on exp, so go well past it
        let token = jwt()
            .issue(&worker(), Generation(1), Second(-3_600))
            .unwrap();
        assert!(matches!(
            jwt().validate(&token),
            Err(DomainError::NotAllowed(_))
        ));
    }

    #[test]
    fn a_token_under_another_secret_is_refused() {
        let token = WorkerJwt::new("another-secret".into())
            .issue(&worker(), Generation(1), Second(60))
            .unwrap();
        assert!(matches!(
            jwt().validate(&token),
            Err(DomainError::NotAllowed(_))
        ));
    }

    #[test]
    fn a_users_session_token_is_not_a_workers() {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp::now(),
            exp: Timestamp(Timestamp::now().0 + 3_600),
        };
        let session = jwt::sign(&claims, SECRET.as_bytes()).unwrap();
        assert!(matches!(
            jwt().validate(&session),
            Err(DomainError::NotAllowed(_))
        ));
    }

    /// and the other way: a worker must not be let in where a user is required
    #[test]
    fn a_workers_token_is_not_a_session() {
        let token = jwt().issue(&worker(), Generation(1), Second(60)).unwrap();
        let sessions = JwtValidator::new(SECRET.into(), Timestamp(0));
        assert!(matches!(
            sessions.validate(&token),
            Err(DomainError::NotAllowed(_))
        ));
    }
}

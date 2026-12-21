use domain::errors::DomainError;
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use pkg::{
    auth::claims::{WorkerClaims, WorkerId, JWT},
    types::{
        time::{Second, Timestamp},
        unit::Generation,
    },
};

use crate::application::ports::clients::worker_token::{WorkerTokenIssuer, WorkerTokenValidator};

/// Worker tokens, HS256 under the same secret as the sessions. The two stay apart by their
/// claims (`WorkerClaims` against `AuthClaims`), so neither decodes as the other: see the tests.
pub struct WorkerJwt {
    secret: String,
}

// by hand, so the secret can't be printed with the struct that holds it
impl std::fmt::Debug for WorkerJwt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerJwt").finish_non_exhaustive()
    }
}

impl WorkerJwt {
    pub fn new(secret: String) -> Self {
        Self { secret }
    }

    fn validation(&self) -> Validation {
        let mut validation = Validation::new(Algorithm::HS256);
        // no `aud` claim is issued, so don't require/validate one
        validation.validate_aud = false;
        validation
    }

    fn decode(
        &self,
        jwt: &JWT,
        validation: &Validation,
    ) -> Result<WorkerClaims, jsonwebtoken::errors::Error> {
        let key = DecodingKey::from_secret(self.secret.as_bytes());
        decode::<WorkerClaims>(&jwt.0, &key, validation).map(|data| data.claims)
    }
}

impl WorkerTokenIssuer for WorkerJwt {
    fn issue(
        &self,
        worker: &WorkerId,
        generation: Generation,
        lifetime: Second,
    ) -> Result<JWT, DomainError> {
        let iat = Timestamp::now();
        let claims = WorkerClaims {
            worker: worker.clone(),
            generation,
            iat,
            exp: Timestamp(iat.0 + lifetime.0),
        };
        encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.secret.as_bytes()),
        )
        .map(JWT)
        .map_err(|e| DomainError::Serialize(e.to_string()))
    }
}

impl WorkerTokenValidator for WorkerJwt {
    fn read_expired(&self, jwt: &JWT) -> Option<WorkerClaims> {
        let mut validation = self.validation();
        validation.validate_exp = false;
        self.decode(jwt, &validation).ok()
    }

    fn validate(&self, jwt: &JWT) -> Result<WorkerClaims, DomainError> {
        self.decode(jwt, &self.validation())
            .map_err(|e| DomainError::NotAllowed(format!("worker token: {e}")))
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

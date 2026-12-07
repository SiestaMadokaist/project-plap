use domain::errors::DomainError;
use pkg::{
    auth::claims::{AuthClaims, JWT},
    types::time::Timestamp,
};

use crate::{application::ports::clients::token::TokenValidator, infras::authorizer::jwt};

/// Checks the HS256 session tokens `EthAuth` issues.
pub struct JwtValidator {
    secret: String,
    /// tokens issued before this `iat` are rejected even if unexpired
    min_iat: Timestamp,
}

impl JwtValidator {
    pub fn new(secret: String, min_iat: Timestamp) -> Self {
        Self { secret, min_iat }
    }
}

impl TokenValidator for JwtValidator {
    fn validate(&self, jwt: &JWT) -> Result<AuthClaims, DomainError> {
        let claims = jwt::decode_claims(jwt, self.secret.as_bytes())
            .map_err(|e| DomainError::NotAllowed(e.to_string()))?;
        if claims.iat.0 < self.min_iat.0 {
            return Err(DomainError::NotAllowed(
                "token predates the revocation cutoff".into(),
            ));
        }
        Ok(claims)
    }
}

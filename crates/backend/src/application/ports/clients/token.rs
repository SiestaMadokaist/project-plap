use domain::errors::DomainError;
use pkg::auth::claims::{AuthClaims, JWT};

/// Checks a session token. Apart from `Authorizer`, which also issues them and so needs the
/// server's signing key: something that only checks shouldn't have it.
#[cfg_attr(test, mockall::automock)]
pub trait TokenValidator {
    fn validate(&self, jwt: &JWT) -> Result<AuthClaims, DomainError>;
}

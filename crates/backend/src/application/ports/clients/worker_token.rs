use domain::errors::DomainError;
use pkg::{
    auth::claims::{WorkerClaims, WorkerId, JWT},
    types::{time::Second, unit::Generation},
};

/// Mints the token a machine is spawned with. Apart from `TokenValidator`: whoever only checks
/// tokens shouldn't be able to make them.
#[cfg_attr(test, mockall::automock)]
pub trait WorkerTokenIssuer {
    /// A token for `worker` at `generation` (the one the claim gave), good for `lifetime` from
    /// now. The lifetime is the machine's: when the token expires the machine has nothing to call
    /// the api with.
    fn issue(
        &self,
        worker: &WorkerId,
        generation: Generation,
        lifetime: Second,
    ) -> Result<JWT, DomainError>;
}

/// Checks what `WorkerTokenIssuer` made, and nothing a user's session token says. It checks the
/// token only: whether the slot still accepts it is `Worker::accepts`, with the row.
#[cfg_attr(test, mockall::automock)]
pub trait WorkerTokenValidator {
    /// `NotAllowed` for a token that is a user's, expired, or not ours.
    fn validate(&self, jwt: &JWT) -> Result<WorkerClaims, DomainError>;

    /// The claims of a token that is **ours but has run out**: the signature is checked, the `exp`
    /// is not. `None` for anything else (not a worker token, another secret, a user's session,
    /// garbage). It exists for one thing: to say *whose* expired token is still calling, so the
    /// owner can be told. Its answer never lets anyone in, and the caller must not treat it as
    /// a login.
    fn read_expired(&self, jwt: &JWT) -> Option<WorkerClaims>;
}

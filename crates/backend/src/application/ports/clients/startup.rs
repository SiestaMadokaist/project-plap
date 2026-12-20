use domain::errors::DomainError;
use pkg::{
    auth::claims::WorkerId,
    types::{
        crypto::{Eth0x, EthSign},
        time::Timestamp,
    },
};

/// Who signed a startup ticket. Narrow on purpose: it recovers the signer and nothing else.
/// Whether the ticket is fresh, whether the signer may, and what the slot is are the usecase's,
/// from the row and the clock. The crypto stays in the adapter (`infras::authorizer::startup`).
#[cfg_attr(test, mockall::automock)]
pub trait StartupTicketVerifier {
    /// The address that signed `pkg::auth::startup::startup_message(name, iat)`. `NotAllowed` for a
    /// signature that can't be parsed or recovered: the same answer for every way it can be wrong,
    /// so a caller learns nothing about which part failed.
    fn signer(
        &self,
        name: &WorkerId,
        iat: Timestamp,
        signature: &EthSign,
    ) -> Result<Eth0x, DomainError>;
}

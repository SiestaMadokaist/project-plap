use domain::errors::DomainError;
use pkg::{
    auth::claims::WorkerId,
    types::{
        crypto::{Eth0x, EthSign},
        time::Timestamp,
    },
};

use crate::application::ports::clients::startup::StartupTicketVerifier;

/// Recovers the wallet that signed a startup ticket (`ecdsa::recover` over
/// `eip191(startup_message(..))`). Stateless: no key, nothing to configure.
#[derive(Debug, Default)]
pub struct EthTicketVerifier;

impl StartupTicketVerifier for EthTicketVerifier {
    fn signer(
        &self,
        _name: &WorkerId,
        _iat: Timestamp,
        _signature: &EthSign,
    ) -> Result<Eth0x, DomainError> {
        todo!("startup: recover(eip191(startup_message(name, iat)), signature).address(); any failure is NotAllowed")
    }
}

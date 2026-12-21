use domain::errors::DomainError;
use pkg::{
    auth::{
        claims::{WorkerId, WorkerInstanceId},
        startup::startup_message,
    },
    types::{
        crypto::{Eth0x, EthSign},
        time::Timestamp,
    },
};

use crate::{
    application::ports::clients::startup::StartupTicketVerifier,
    infras::authorizer::ecdsa::{eip191, recover},
};

/// Recovers the wallet that signed a startup ticket (`ecdsa::recover` over
/// `eip191(startup_message(..))`). Stateless: no key, nothing to configure.
#[derive(Debug, Default)]
pub struct EthTicketVerifier;

impl StartupTicketVerifier for EthTicketVerifier {
    fn signer(
        &self,
        name: &WorkerId,
        instance: &WorkerInstanceId,
        iat: Timestamp,
        signature: &EthSign,
    ) -> Result<Eth0x, DomainError> {
        // one answer for every way it can be wrong (bad hex, bad length, no recovery)
        let refused = |_| DomainError::NotAllowed("startup".into());
        let message = eip191(&startup_message(name, instance, iat));
        recover(&message, signature)
            .and_then(|key| key.address())
            .map_err(refused)
    }
}

#[cfg(test)]
mod tests {
    use pkg::types::crypto::EthPriv;

    use super::*;
    use crate::infras::authorizer::ecdsa::PrivKey;

    /// Hardhat's public dev account 0: never holds funds.
    const KEY: &str = "ac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
    const ADDRESS: &str = "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266";

    fn sign(name: &str, instance: &str, iat: i64) -> EthSign {
        let key = PrivKey::new(&EthPriv::try_from(KEY).unwrap()).unwrap();
        key.sign(&eip191(&startup_message(
            &WorkerId(name.into()),
            &WorkerInstanceId(instance.into()),
            Timestamp(iat),
        )))
    }

    fn signer(name: &str, instance: &str, iat: i64, sig: &EthSign) -> Result<Eth0x, DomainError> {
        EthTicketVerifier.signer(
            &WorkerId(name.into()),
            &WorkerInstanceId(instance.into()),
            Timestamp(iat),
            sig,
        )
    }

    #[test]
    fn the_signer_of_the_ticket_is_recovered() {
        let sig = sign("dash1", "i-abc", 1_700_000_000);
        let who = signer("dash1", "i-abc", 1_700_000_000, &sig).unwrap();
        assert_eq!(who.get().s, ADDRESS);
    }

    #[test]
    fn a_ticket_for_another_slot_machine_or_time_names_somebody_else_or_nobody() {
        let sig = sign("dash1", "i-abc", 1_700_000_000);
        // the recovery still yields *an* address, but not the signer's: the user lookup refuses it
        for (name, instance, iat) in [
            ("dash2", "i-abc", 1_700_000_000),
            ("dash1", "i-def", 1_700_000_000),
            ("dash1", "i-abc", 1_700_000_001),
        ] {
            match signer(name, instance, iat, &sig) {
                Ok(who) => assert_ne!(who.get().s, ADDRESS),
                Err(e) => assert!(matches!(e, DomainError::NotAllowed(_))),
            }
        }
    }

    #[test]
    fn a_signature_that_cant_be_read_is_one_refusal() {
        let short = EthSign::try_from("0x1234").unwrap();
        assert!(matches!(
            signer("dash1", "i-abc", 1, &short),
            Err(DomainError::NotAllowed(m)) if m == "startup"
        ));
    }
}

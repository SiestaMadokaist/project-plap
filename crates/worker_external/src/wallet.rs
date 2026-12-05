use anyhow::anyhow;
use dto::resources::login::ServerChallenge;
use k256::ecdsa::SigningKey;
use pkg::types::crypto::{Eth0x, EthPriv, EthSign};
use sha3::{Digest, Keccak256};

/// Ethereum encodes the recovery id as `v = 27 + recid`.
const V_OFFSET: u8 = 27;

/// A wallet that can only sign the api's login challenge.
pub struct Wallet {
    key: SigningKey,
    address: Eth0x,
}

fn keccak(msg: &[u8]) -> [u8; 32] {
    Keccak256::digest(msg).into()
}

/// what a wallet's `personal_sign` actually hashes
fn eip191(msg: &str) -> Vec<u8> {
    format!("\x19Ethereum Signed Message:\n{}{}", msg.len(), msg).into_bytes()
}

impl Wallet {
    pub fn new(privkey: &EthPriv) -> anyhow::Result<Self> {
        let hex = privkey.as_hex().s.trim_start_matches("0x");
        let bytes = hex::decode(hex).map_err(|_| anyhow!("the private key isn't valid hex"))?;
        let key = SigningKey::from_slice(&bytes)
            .map_err(|_| anyhow!("the private key isn't a valid secp256k1 key"))?;
        // keccak256 of the uncompressed public key without its `0x04` tag, last 20 bytes
        let point = key.verifying_key().to_sec1_point(false);
        let hash = keccak(&point.as_bytes()[1..]);
        let address = Eth0x::eth(&format!("0x{}", hex::encode(&hash[12..])))
            .map_err(|e| anyhow!("derived an invalid address: {e}"))?;
        Ok(Self { key, address })
    }

    pub fn address(&self) -> &Eth0x {
        &self.address
    }

    /// signs the challenge the way a wallet's `personal_sign` does
    pub fn sign_login(&self, challenge: &ServerChallenge) -> EthSign {
        let (sig, rec) = self
            .key
            .sign_prehash_recoverable(&keccak(&eip191(&challenge.sign_message())));
        let mut bytes = sig.to_bytes().to_vec();
        bytes.push(rec.to_byte() + V_OFFSET);
        EthSign::try_from(format!("0x{}", hex::encode(bytes)).as_str())
            .expect("hex::encode output is valid hex")
    }
}

#[cfg(test)]
mod tests {
    use k256::ecdsa::{RecoveryId, Signature, VerifyingKey};
    use pkg::types::{
        hex::zx,
        time::{Second, Timestamp},
    };

    use super::*;

    /// Hardhat/Ganache well-known dev account 0: public, deterministic, never holds funds.
    const PRIVKEY: &str = "ac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
    const ADDRESS: &str = "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266";

    pub fn wallet() -> Wallet {
        Wallet::new(&EthPriv::try_from(PRIVKEY).unwrap()).unwrap()
    }

    pub fn challenge(address: &Eth0x) -> ServerChallenge {
        let iat = Timestamp(1_000);
        let exp = Timestamp(1_000 + Second(300).0);
        let code = zx(&"ab".repeat(32)).unwrap();
        ServerChallenge::new(
            address.clone(),
            iat,
            exp,
            code,
            EthSign::try_from(format!("0x{}", "11".repeat(65)).as_str()).unwrap(),
        )
    }

    /// what the api does: the address that signed `eip191(sign_message)`
    fn signer_of(challenge: &ServerChallenge, sign: &EthSign) -> String {
        let bytes = hex::decode(sign.as_hex().s.trim_start_matches("0x")).unwrap();
        assert_eq!(bytes.len(), 65);
        let sig = Signature::from_slice(&bytes[..64]).unwrap();
        let rec = RecoveryId::from_byte(bytes[64] - V_OFFSET).unwrap();
        let hash = keccak(&eip191(&challenge.sign_message()));
        let key = VerifyingKey::recover_from_prehash(&hash, &sig, rec).unwrap();
        let point = key.to_sec1_point(false);
        format!("0x{}", hex::encode(&keccak(&point.as_bytes()[1..])[12..]))
    }

    #[test]
    fn derives_the_known_address() {
        assert_eq!(wallet().address().get().s, ADDRESS);
    }

    #[test]
    fn login_signature_recovers_to_the_wallet() {
        let wallet = wallet();
        let challenge = challenge(wallet.address());
        let sign = wallet.sign_login(&challenge);
        assert_eq!(signer_of(&challenge, &sign), ADDRESS);
    }

    #[test]
    fn rejects_a_key_that_is_not_a_key() {
        assert!(Wallet::new(&EthPriv::try_from("0x1234").unwrap()).is_err());
    }
}

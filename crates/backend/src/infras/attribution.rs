use hmac::{Hmac, Mac};
use pkg::{
    auth::{
        attribution::{Attribution, MAC_HEX_LEN},
        claims::Username,
    },
    types::time::Timestamp,
};
use sha2::Sha256;

use crate::application::ports::clients::attribution::AttributionSigner;

/// shortest secret accepted: a short one can be guessed
const MIN_SECRET_LEN: usize = 16;

/// HMAC-SHA256 over `plap-output-v1:<username>:<issued_at>`. The prefix keeps the mac from
/// meaning anything else the same secret might be used for.
pub struct HmacAttribution {
    secret: Vec<u8>,
}

// the secret is not printed
impl std::fmt::Debug for HmacAttribution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HmacAttribution").finish_non_exhaustive()
    }
}

impl HmacAttribution {
    pub fn new(secret: &str) -> Result<Self, String> {
        if secret.len() < MIN_SECRET_LEN {
            return Err(format!(
                "the secret must be at least {MIN_SECRET_LEN} characters"
            ));
        }
        Ok(Self {
            secret: secret.as_bytes().to_vec(),
        })
    }

    fn mac(&self, username: &Username, issued_at: Timestamp) -> Hmac<Sha256> {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.secret).expect("hmac takes any key length");
        mac.update(format!("plap-output-v1:{username}:{}", issued_at.0).as_bytes());
        mac
    }
}

impl AttributionSigner for HmacAttribution {
    fn sign(&self, username: &Username, issued_at: Timestamp) -> Attribution {
        let mac = hex::encode(self.mac(username, issued_at).finalize().into_bytes());
        Attribution {
            username: username.clone(),
            issued_at,
            mac,
        }
    }

    fn verify(&self, attribution: &Attribution) -> bool {
        if attribution.mac.len() != MAC_HEX_LEN {
            return false;
        }
        let Ok(given) = hex::decode(&attribution.mac) else {
            return false;
        };
        // compared in constant time
        self.mac(&attribution.username, attribution.issued_at)
            .verify_slice(&given)
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signer(secret: &str) -> HmacAttribution {
        HmacAttribution::new(secret).unwrap()
    }

    fn alice() -> Username {
        Username("alice".into())
    }

    #[test]
    fn what_was_signed_verifies() {
        let signer = signer("a-secret-of-some-length");
        let signed = signer.sign(&alice(), Timestamp(1_796_262_345));
        assert_eq!(signed.mac.len(), MAC_HEX_LEN);
        assert!(signer.verify(&signed));
    }

    #[test]
    fn nothing_else_does() {
        let signer = signer("a-secret-of-some-length");
        let signed = signer.sign(&alice(), Timestamp(100));
        // another user, another time
        let other_user = Attribution {
            username: Username("bob".into()),
            ..signed.clone()
        };
        let other_time = Attribution {
            issued_at: Timestamp(101),
            ..signed.clone()
        };
        // a mac made with another secret, one cut short, one that isn't hex
        let foreign = self::signer("another-secret-of-length").sign(&alice(), Timestamp(100));
        let short = Attribution {
            mac: signed.mac[..32].to_string(),
            ..signed.clone()
        };
        let not_hex = Attribution {
            mac: "z".repeat(MAC_HEX_LEN),
            ..signed.clone()
        };
        for forged in [other_user, other_time, foreign, short, not_hex] {
            assert!(!signer.verify(&forged), "{forged:?}");
        }
    }

    #[test]
    fn a_short_secret_is_refused_and_never_printed() {
        assert!(HmacAttribution::new("short").is_err());
        let shown = format!("{:?}", signer("a-secret-of-some-length"));
        assert!(!shown.contains("secret"));
    }
}

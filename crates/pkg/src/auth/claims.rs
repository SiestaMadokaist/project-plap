use serde::{Deserialize, Serialize};

use crate::{
    displayable,
    types::{error::FormatError, strings::StringFormat, time::Timestamp},
};

/// Lowercase ascii letters, digits, `_` and `-`, and not empty.
///
/// Reading one from anywhere (a token, the database, a request) goes through the same check.
/// The rule keeps names safe to put in a path or a file name: there is no `/`, `.` or space.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Username(pub String);

impl std::fmt::Display for Username {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl StringFormat for Username {
    fn validate(s: &str) -> Result<(), FormatError> {
        let allowed = s
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        if s.is_empty() || !allowed {
            let message =
                format!("username must be lowercase letters, digits, '_' and '-' only, got {s:?}");
            return Err(FormatError::InvalidContent(message));
        }
        Ok(())
    }

    fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Username {
    type Error = FormatError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::validate(&value)?;
        Ok(Self(value))
    }
}

impl From<Username> for String {
    fn from(value: Username) -> String {
        value.0
    }
}

/// Payload of an issued session token. The HS256 MAC over these fields (keyed by the
/// server `secret`) is the only integrity check performed on it - there is no
/// separate asymmetric signature here, unlike the challenge exchange. Signing and
/// decoding live in the backend (`infras::authorizer::jwt`); this crate only carries the data.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AuthClaims {
    pub username: Username,
    /// 0x-prefixed, checksum-less hex Ethereum address the token was issued to.
    pub sub: String,
    /// issued-at, unix seconds.
    pub iat: Timestamp,
    /// expiry, unix seconds.
    pub exp: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct JWT(pub String);
displayable!(JWT);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_usernames_are_accepted() {
        for name in [
            "alice",
            "dash_worker",
            "dash-worker",
            "frontend-red",
            "a1",
            "_x",
            "-",
            "007",
        ] {
            assert!(Username::try_from(name.to_string()).is_ok(), "{name}");
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for name in [
            "",
            "Alice",
            "dash worker",
            "a b",
            "a/b",
            "../x",
            "a.b",
            "é",
            "a\n",
            " a",
            "ALICE",
        ] {
            assert!(Username::try_from(name.to_string()).is_err(), "{name:?}");
        }
    }

    #[test]
    fn reading_one_is_checked_too() {
        let claims = |name: &str| {
            serde_json::from_value::<AuthClaims>(serde_json::json!({
                "username": name, "sub": "0x0", "iat": 1, "exp": 2
            }))
        };
        assert_eq!(claims("alice").unwrap().username.0, "alice");
        assert_eq!(claims("dash-worker").unwrap().username.0, "dash-worker");
        assert!(claims("Dash-Worker").is_err());
        // and written back as the plain string it was
        let user = Username::try_from("alice".to_string()).unwrap();
        assert_eq!(serde_json::to_value(&user).unwrap(), "alice");
    }
}

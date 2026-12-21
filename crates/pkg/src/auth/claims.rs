use serde::{Deserialize, Serialize};

use crate::{
    displayable,
    types::{error::FormatError, strings::StringFormat, time::Timestamp, unit::Generation},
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

// Who a worker is: the name in its token. Not a `Username`: a worker is not a user, and the two
// never stand for each other. (Open: give it the same character rule as `Username`, which keeps
// a name safe in a path or a tag.)
crate::macros::id_type!(WorkerId);

// A machine, in the words of the platform it runs on: an EC2 instance id, a dash instance id.
// Here and not in `domain` because a startup ticket is signed over it (`auth::startup`).
crate::macros::id_type!(WorkerInstanceId);

/// What a worker's token says. A different type from `AuthClaims` on purpose, so that neither
/// token can be read as the other: a user's has no `worker`, a worker's has no `username`. That
/// is the whole separation of the two: `Context::auth()` is `None` for a worker, so every usecase
/// that wants a user refuses a worker with no check of its own.
///
/// Minted by the api when it spawns a machine (`WorkerTokenIssuer`), and handed to the machine in
/// its startup command: the worker never logs in. `exp` is how long the machine may run. (The
/// local worker's is minted by hand, for a day or so, and renewed when its process is restarted.)
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct WorkerClaims {
    pub worker: WorkerId,
    /// The generation of the slot this token was made for: a slot is claimed again and again, and
    /// the token of a machine that is gone must not open the next one. The row says which one is
    /// current (`Worker::accepts`).
    pub generation: Generation,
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

#[cfg(test)]
mod worker_claims_tests {
    use super::*;

    #[test]
    fn a_users_token_is_not_a_workers() {
        let user = serde_json::json!({
            "username": "alice", "sub": "0x0", "iat": 1, "exp": 2
        });
        assert!(serde_json::from_value::<AuthClaims>(user.clone()).is_ok());
        assert!(serde_json::from_value::<WorkerClaims>(user).is_err());
    }

    #[test]
    fn a_workers_token_is_not_a_users() {
        let worker = serde_json::json!({ "worker": "dash-1", "generation": 3, "iat": 1, "exp": 2 });
        assert!(serde_json::from_value::<WorkerClaims>(worker.clone()).is_ok());
        assert!(serde_json::from_value::<AuthClaims>(worker).is_err());
    }

    /// the case that would make the separation worthless: a worker named like a user
    #[test]
    fn a_worker_named_like_a_user_is_still_not_that_user() {
        let worker = serde_json::json!({ "worker": "alice", "generation": 1, "iat": 1, "exp": 2 });
        assert!(serde_json::from_value::<AuthClaims>(worker).is_err());
    }
}

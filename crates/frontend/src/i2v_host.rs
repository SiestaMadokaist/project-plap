//! Which API a queued image-to-video scene is sent through, picked on the controls
//! page and kept in the browser.

use gloo_storage::{LocalStorage, Storage};
use serde::{Deserialize, Serialize};

use crate::env::ENV;

const KEY: &str = "plap.i2v_host";

/// The two APIs an i2v scene can be queued on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum I2vHost {
    /// `PLAP_API_LOCAL`
    Local,
    /// `PLAP_API_REMOTE`
    #[default]
    Remote,
}

impl I2vHost {
    pub const ALL: [I2vHost; 2] = [I2vHost::Local, I2vHost::Remote];

    pub fn label(self) -> &'static str {
        match self {
            I2vHost::Local => "Local",
            I2vHost::Remote => "Remote",
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            I2vHost::Local => ENV.api_local,
            I2vHost::Remote => ENV.api_remote,
        }
    }

    /// What the browser kept, or the default.
    pub fn load() -> Self {
        LocalStorage::get(KEY).unwrap_or_default()
    }

    pub fn save(self) {
        // storage can be full or blocked, and then the choice just isn't kept
        let _ = LocalStorage::set(KEY, self);
    }
}

#[cfg(test)]
mod tests {
    use super::I2vHost;

    #[test]
    fn the_kept_names_stay_the_same() {
        // what an earlier version stored has to keep reading
        assert_eq!(serde_json::to_string(&I2vHost::Local).unwrap(), "\"local\"");
        assert_eq!(
            serde_json::from_str::<I2vHost>("\"remote\"").unwrap(),
            I2vHost::Remote
        );
    }
}

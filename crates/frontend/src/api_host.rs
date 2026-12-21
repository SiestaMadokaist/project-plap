//! Which API each kind of work is sent to, picked on the controls page and kept in the
//! browser.

use gloo_storage::{LocalStorage, Storage};
use leptos::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{env::ENV, stored::use_stored};

/// The two APIs work can be sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiHost {
    /// `PLAP_API_LOCAL`
    Local,
    /// `PLAP_API_REMOTE`
    Remote,
}

impl ApiHost {
    pub const ALL: [ApiHost; 2] = [ApiHost::Local, ApiHost::Remote];

    pub fn label(self) -> &'static str {
        match self {
            ApiHost::Local => "Local",
            ApiHost::Remote => "Remote",
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            ApiHost::Local => ENV.api_local,
            ApiHost::Remote => ENV.api_remote,
        }
    }
}

/// What has its own choice of API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    T2i,
    I2v,
    Refine,
}

impl Work {
    pub const ALL: [Work; 3] = [Work::T2i, Work::I2v, Work::Refine];

    pub fn label(self) -> &'static str {
        match self {
            Work::T2i => "Text to image",
            Work::I2v => "Image to video",
            Work::Refine => "Refine",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Work::T2i => "plap.t2i_host",
            Work::I2v => "plap.i2v_host",
            Work::Refine => "plap.refine_host",
        }
    }

    fn default_host(self) -> ApiHost {
        match self {
            Work::T2i | Work::Refine => ApiHost::Local,
            Work::I2v => ApiHost::Remote,
        }
    }

    /// What the browser kept, or the default.
    pub fn load(self) -> ApiHost {
        LocalStorage::get(self.key()).unwrap_or_else(|_| self.default_host())
    }

    pub fn save(self, host: ApiHost) {
        // storage can be full or blocked, and then the choice just isn't kept
        let _ = LocalStorage::set(self.key(), host);
    }
}

/// The choice for `work`, following the one made in another tab.
pub fn use_host(work: Work) -> RwSignal<ApiHost> {
    use_stored(work.key(), move || work.load())
}

#[cfg(test)]
mod tests {
    use super::{ApiHost, Work};

    #[test]
    fn the_kept_names_stay_the_same() {
        // what an earlier version stored has to keep reading
        assert_eq!(serde_json::to_string(&ApiHost::Local).unwrap(), "\"local\"");
        assert_eq!(
            serde_json::from_str::<ApiHost>("\"remote\"").unwrap(),
            ApiHost::Remote
        );
        assert_eq!(Work::I2v.key(), "plap.i2v_host");
    }

    #[test]
    fn each_work_keeps_its_own_choice() {
        let keys = Work::ALL.map(Work::key);
        assert!(keys[0] != keys[1] && keys[1] != keys[2] && keys[0] != keys[2]);
    }
}

//! What it takes to start a worker's machine from a signed ticket (`StartupSvc`): the pure
//! decisions, so the usecase only has to do the I/O in order.

use pkg::types::time::{Second, Timestamp};
use serde::Deserialize;

use crate::{errors::DomainError, worker::Worker};

/// How far from now a ticket's `iat` may be, either way (our clock and the signer's differ a
/// little). A ticket is on its way for the length of an ssh login, so this is short on purpose:
/// it is the whole window in which a captured ticket can be used again. Seconds.
pub const TICKET_WINDOW: Second = Second(60);

/// Where, in the model storage (private), the list of what a dash machine downloads is. Not a
/// secret and not personal: what is in the bucket is.
pub const MANIFEST_PATH: &str = "comfyui/setup/dash/manifest.json";

/// `|now - iat| <= TICKET_WINDOW`. A ticket from the future (beyond the window) is stale too.
pub fn ticket_is_fresh(_iat: Timestamp, _now: Timestamp) -> bool {
    todo!("startup: within TICKET_WINDOW of now, in both directions")
}

/// What a ticket does to the slot it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupStep {
    /// the slot is free: take it (`Terminated -> Starting`, `generation + 1`)
    Claim,
    /// the slot is held (`Starting` or `Active`): the machine is the one this ticket is for, or
    /// the first attempt failed half-way. Give it a token for the *same* generation; never bump it.
    Reissue,
}

/// Decides from the row alone. Refused (`NotAllowed`, one message for all of them): a platform
/// that is not `Dash` (EC2 gets its token in its user-data, `Local`'s is made by hand).
pub fn startup_step(_worker: &Worker) -> Result<StartupStep, DomainError> {
    todo!("startup: Dash only; Terminated is Claim, Starting and Active are Reissue")
}

/// How long a token for this slot may live: what is left of its `maximum_lifetime`, counted from
/// `spawned_at` (our own clock, the reaper's), so a token never outlives its machine, and a retry
/// near the end gets less, not a fresh three hours. `None` when nothing is left.
pub fn token_lifetime(_worker: &Worker, _now: Timestamp) -> Option<Second> {
    todo!("startup: spawned_at + maximum_lifetime - now, None when it is not positive")
}

/// What a dash machine downloads before it starts, kept as a JSON file in the model storage at
/// [`MANIFEST_PATH`] so that adding a file is an upload and not a deploy.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StartupManifest {
    pub files: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ManifestEntry {
    /// the file name the machine saves it as: a plain name, no `/` and no `..` (checked when the
    /// manifest is read; the machine writes it into its own folder)
    pub name: String,
    /// where it is in the model storage
    pub path: String,
    /// checked by the machine after the download, when set
    #[serde(default)]
    pub sha256: Option<String>,
}

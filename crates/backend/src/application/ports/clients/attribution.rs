use pkg::{
    auth::{attribution::Attribution, claims::Username},
    types::time::Timestamp,
};

/// Makes and checks the proof that an output file was asked for by a user.
///
/// Only the api holds the key, so a worker that finds the proof in a file name can pass it back
/// but not make one for anyone else.
pub trait AttributionSigner {
    /// the proof that `username` asked at `issued_at`
    fn sign(&self, username: &Username, issued_at: Timestamp) -> Attribution;
    /// whether `attribution` is one `sign` made
    fn verify(&self, attribution: &Attribution) -> bool;
}

//! How an output file says who asked for it.
//!
//! The api names the file ComfyUI saves `<username>-<issued_at>-<mac>`, with a mac only the api
//! can make (see `backend`'s `HmacAttribution`). The worker that finds the file reads the name
//! and hands the parts back, and the api checks them. The worker never holds the key, so it
//! can pass a name along but not make one.
//!
//! A stem may go on with `.<draft>`: which of the user's drafts the file is a preview of. It is
//! not part of the proof. ComfyUI's counter may also be followed by `_<n>`, which some nodes add
//! to the files of a batch.
//!
//! A username may hold `-`, so the name is read from its end: the mac has a fixed length and
//! the time is only digits, whatever is left in front is the username.

use crate::{auth::claims::Username, types::time::Timestamp};

/// length of the mac, in hex digits (HMAC-SHA256)
pub const MAC_HEX_LEN: usize = 64;

/// between the proof and the draft in a stem; no username holds it
const DRAFT_SEPARATOR: char = '.';

/// `stem`, saying which draft the file is for.
pub fn stem_for_draft(stem: &str, draft: &str) -> String {
    format!("{stem}{DRAFT_SEPARATOR}{draft}")
}

/// The draft an output file is for, if its name says one.
pub fn draft_of_file_name(name: &str) -> Option<&str> {
    Attribution::from_file_name(name)?;
    let (_, draft) = saved_stem(name)?.split_once(DRAFT_SEPARATOR)?;
    Some(draft)
}

fn is_counter(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// the stem of a file ComfyUI saved: the name without folder, extension and counter
fn saved_stem(name: &str) -> Option<&str> {
    let name = name.rsplit(['/', '\\']).next()?;
    let (mut stem, _extension) = name.rsplit_once('.')?;
    // the number of a file in its batch: `_01`, after the counter
    if let Some((rest, number)) = stem.rsplit_once('_') {
        if is_counter(number) {
            stem = rest;
        }
    }
    // ComfyUI's counter: `_00001_`
    let (stem, counter) = stem.strip_suffix('_')?.rsplit_once('_')?;
    is_counter(counter).then_some(stem)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribution {
    pub username: Username,
    /// when the api made it, unix seconds
    pub issued_at: Timestamp,
    /// lowercase hex
    pub mac: String,
}

impl Attribution {
    /// The part of the file name that comes before ComfyUI's own counter and extension.
    pub fn file_stem(&self) -> String {
        format!("{}-{}-{}", self.username, self.issued_at.0, self.mac)
    }

    /// Reads it back from a file ComfyUI saved: `<stem>_<counter>_.<extension>`, in any
    /// folder. `None` for any file that isn't named like one.
    pub fn from_file_name(name: &str) -> Option<Self> {
        let stem = saved_stem(name)?;
        let stem = stem
            .split_once(DRAFT_SEPARATOR)
            .map_or(stem, |(proof, _draft)| proof);
        // then, from the end: the mac, the time, and the username is what is left
        let (rest, mac) = stem.split_at(stem.len().checked_sub(MAC_HEX_LEN)?);
        if !mac.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')) {
            return None;
        }
        let (rest, issued_at) = rest.strip_suffix('-')?.rsplit_once('-')?;
        if issued_at.is_empty() || !issued_at.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        Some(Self {
            username: Username::try_from(rest.to_string()).ok()?,
            issued_at: Timestamp(issued_at.parse().ok()?),
            mac: mac.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attribution() -> Attribution {
        Attribution {
            username: Username("dash_worker".into()),
            issued_at: Timestamp(1_796_262_345),
            mac: "ab".repeat(32),
        }
    }

    #[test]
    fn the_stem_reads_back_from_what_comfyui_saves() {
        let a = attribution();
        let saved = format!("{}_00001_.mp4", a.file_stem());
        assert_eq!(Attribution::from_file_name(&saved), Some(a.clone()));
        // in a folder, and with a longer counter
        let nested = format!("video/{}_123456_.mp4", a.file_stem());
        assert_eq!(Attribution::from_file_name(&nested), Some(a));
    }

    #[test]
    fn a_username_with_dashes_and_digits_reads_back() {
        for name in ["dash-worker", "a-1", "frontend-red-2", "bob-123", "x_y-z"] {
            let a = Attribution {
                username: Username(name.into()),
                ..attribution()
            };
            let saved = format!("video/{}_00007_.mp4", a.file_stem());
            assert_eq!(Attribution::from_file_name(&saved), Some(a), "{name}");
        }
    }

    #[test]
    fn other_files_are_not_attributed() {
        let a = attribution();
        let stem = a.file_stem();
        let bad = [
            "LTX_2.3_i2v_00003_.mp4".to_string(),
            "photo.png".to_string(),
            // not a username
            format!("Dash-{}-{}_00001_.mp4", a.issued_at.0, a.mac),
            format!("dash worker-{}-{}_00001_.mp4", a.issued_at.0, a.mac),
            // timestamp or mac that aren't what they should be
            format!("dash_worker-12x-{}_00001_.mp4", a.mac),
            format!("dash_worker-1-{}_00001_.mp4", "AB".repeat(32)),
            format!("dash_worker-1-{}_00001_.mp4", "ab".repeat(31)),
            format!("dash_worker--{}_00001_.mp4", a.mac),
            // nothing, or something else, of ComfyUI's after the mac
            format!("{stem}.mp4"),
            format!("{stem}x_00001_.mp4"),
            format!("{stem}_00001.mp4"),
            format!("{stem}_x_.mp4"),
            String::new(),
        ];
        for name in bad {
            assert_eq!(Attribution::from_file_name(&name), None, "{name:?}");
        }
    }

    #[test]
    fn a_draft_and_a_batch_number_leave_the_proof_as_it_was() {
        let proof = Attribution {
            username: Username::try_from("al-ice_1".to_string()).unwrap(),
            issued_at: Timestamp(100),
            mac: "ab".repeat(32),
        };
        let stem = stem_for_draft(&proof.file_stem(), "al-ice_1-1700000000000000");
        for name in [
            format!("video/{stem}_00001_.mp4"),
            format!("2026-12-16/{stem}_00001__01.webp"),
        ] {
            assert_eq!(
                Attribution::from_file_name(&name),
                Some(proof.clone()),
                "{name}"
            );
            assert_eq!(draft_of_file_name(&name), Some("al-ice_1-1700000000000000"));
        }
        let plain = format!("{}_00001_.mp4", proof.file_stem());
        assert_eq!(draft_of_file_name(&plain), None);
        // a dot in a file of someone else's naming says nothing
        assert_eq!(draft_of_file_name("photo.final_00001_.png"), None);
    }
}

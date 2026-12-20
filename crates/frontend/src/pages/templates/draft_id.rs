//! Every draft has an id, so that what is generated from it can be shown on it.

use std::{cell::Cell, collections::HashSet};

use chrono::{DateTime, Utc};
use domain::storyboard::draft::{Draft, DraftID};
use pkg::auth::claims::Username;

/// A new id for a draft of `author`.
pub(super) fn mint(author: &Username) -> DraftID {
    thread_local! {
        static LAST: Cell<i64> = const { Cell::new(0) };
    }
    // the browser's clock only counts milliseconds, and several drafts can be
    // made within one: each id is later than the one before
    let micros = LAST.with(|last| {
        let next = Utc::now().timestamp_micros().max(last.get() + 1);
        last.set(next);
        next
    });
    // only out of range for a clock that is hundreds of thousands of years off
    let at = DateTime::from_timestamp_micros(micros).unwrap_or_default();
    DraftID::new(author.clone(), at)
}

/// Gives an id to every draft without one of its own: those of older storylines,
/// and any that repeats another's.
pub(super) fn fill_ids(drafts: &mut [Draft], author: &Username) {
    let mut taken = HashSet::new();
    for draft in drafts {
        let own = draft.id.clone().filter(|id| !taken.contains(id));
        let id = own.unwrap_or_else(|| mint(author));
        taken.insert(id.clone());
        draft.id = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use domain::storyboard::{draft::DraftID, storyline::StorylineType};
    use pkg::auth::claims::Username;

    use super::{super::blank_draft, fill_ids, mint};

    #[test]
    fn ids_are_readable_and_never_repeat() {
        let author = Username("alice".into());
        let ids: Vec<DraftID> = (0..100).map(|_| mint(&author)).collect();
        for (at, id) in ids.iter().enumerate() {
            // what is saved has to read back
            assert!(DraftID::try_from(id.as_str().to_string()).is_ok());
            assert!(!ids[..at].contains(id));
        }
    }

    #[test]
    fn missing_and_repeated_ids_are_filled_in() {
        let author = Username("alice".into());
        let mut drafts = vec![blank_draft(StorylineType::T2I); 3];
        let kept = mint(&author);
        drafts[1].id = Some(kept.clone());
        drafts[2].id = Some(kept.clone());
        fill_ids(&mut drafts, &author);
        assert_eq!(drafts[1].id, Some(kept.clone()));
        assert!(drafts[0].id.is_some() && drafts[0].id != Some(kept.clone()));
        assert!(drafts[2].id.is_some() && drafts[2].id != Some(kept));
    }
}

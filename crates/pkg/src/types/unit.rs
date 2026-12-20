use serde::{Deserialize, Serialize};

use crate::macros::displayable;

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
pub struct Px(pub i32);

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
pub struct Counter(pub i32);

/// Hundredths of a whole: `Percent(12.0)` is 12%, the same as `Multiplier(0.12)`.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, PartialOrd)]
pub struct Percent(pub f64);

/// A factor: `Multiplier(12.0)` is twelve times, and `Multiplier(0.12)` is 12%, the same as
/// `Percent(12.0)`. `Multiplier(1.0)` is "as it was".
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, PartialOrd)]
pub struct Multiplier(pub f64);

impl From<Percent> for Multiplier {
    fn from(p: Percent) -> Self {
        Multiplier(p.0 / 100.0)
    }
}

impl From<Multiplier> for Percent {
    fn from(m: Multiplier) -> Self {
        Percent(m.0 * 100.0)
    }
}

#[cfg(test)]
mod percent_tests {
    use super::*;

    #[test]
    fn twelve_percent_is_point_twelve_times() {
        assert_eq!(Multiplier::from(Percent(12.0)), Multiplier(0.12));
        assert_eq!(Multiplier::from(Percent(100.0)), Multiplier(1.0));
        assert_eq!(Multiplier::from(Percent(0.0)), Multiplier(0.0));
    }

    #[test]
    fn twelve_times_is_twelve_hundred_percent() {
        assert_eq!(Percent::from(Multiplier(12.0)), Percent(1200.0));
        assert_eq!(Percent::from(Multiplier(1.0)), Percent(100.0));
    }

    #[test]
    fn going_there_and_back_is_the_same_percent_give_or_take_rounding() {
        for p in [0.0, 0.5, 12.0, 33.3, 100.0, 250.0] {
            let back = Percent::from(Multiplier::from(Percent(p)));
            assert!((back.0 - p).abs() < 1e-9, "{p} came back as {}", back.0);
        }
    }
}

/**
 * Which occupancy of a slot: it goes up by one every time the slot is claimed, so what was made
 * for one occupancy (a token) can tell it is not for the next. Only compared for equality with
 * what the row holds. Not a count of anything: no arithmetic, only `next`, and only the claim
 * calls it. A slot made by hand starts at the default, 0. A plain number on the wire.
 */
#[derive(
    Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default,
)]
pub struct Generation(pub u64);
displayable!(Generation);

impl Generation {
    /// the one after this
    pub fn next(self) -> Generation {
        Generation(
            self.0
                .checked_add(1)
                .expect("generation overflow: a slot cannot be claimed any further"),
        )
    }
}

/** 0-based-index eg array */
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Index0(pub i32);

/** 1-based-index */
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Index1(pub i32);

impl Index1 {
    pub fn next(&mut self) {
        self.0 += 1;
    }

    pub fn idx(&self) -> usize {
        let i0 = Index0::from(*self);
        i0.0 as usize
    }
}

impl Index0 {
    pub fn next(&mut self) {
        self.0 += 1;
    }

    pub fn idx(&self) -> usize {
        self.0 as usize
    }
}

pub const INDEX_ZERO: Index0 = Index0(0);
pub const INDEX_FIRST: Index1 = Index1(1);

impl From<usize> for Index0 {
    fn from(value: usize) -> Self {
        Index0(value as i32)
    }
}

impl From<Index1> for Index0 {
    fn from(value: Index1) -> Self {
        Index0(value.0 - 1)
    }
}

impl From<Index0> for Index1 {
    fn from(value: Index0) -> Self {
        Index1(value.0 + 1)
    }
}

#[cfg(test)]
mod tests {
    use crate::types::unit::{Index0, Index1, INDEX_FIRST, INDEX_ZERO};

    #[test]
    fn zero2one() -> std::io::Result<()> {
        let first: Index1 = INDEX_ZERO.into();
        assert_eq!(first.0, 1);
        assert_eq!(first, INDEX_FIRST);
        Ok(())
    }

    #[test]
    fn one2zero() -> std::io::Result<()> {
        let zero: Index0 = INDEX_FIRST.into();
        assert_eq!(zero.0, 0);
        assert_eq!(zero, INDEX_ZERO);
        Ok(())
    }
}

#[cfg(test)]
mod generation_tests {
    use super::*;

    #[test]
    fn a_slot_made_by_hand_starts_at_zero() {
        assert_eq!(Generation::default(), Generation(0));
    }

    #[test]
    fn the_next_is_one_more() {
        assert_eq!(Generation(0).next(), Generation(1));
        assert_eq!(Generation(41).next(), Generation(42));
    }

    #[test]
    fn generations_are_told_apart_by_equality() {
        assert_eq!(Generation(3), Generation(3));
        assert_ne!(Generation(3), Generation(4));
    }

    /// the token and the table carry it as a number, the same as a plain u64
    #[test]
    fn it_is_a_plain_number_on_the_wire() {
        assert_eq!(serde_json::to_string(&Generation(7)).unwrap(), "7");
        assert_eq!(
            serde_json::from_str::<Generation>("7").unwrap(),
            Generation(7)
        );
        assert!(serde_json::from_str::<Generation>("\"7\"").is_err());
        assert!(serde_json::from_str::<Generation>("-1").is_err());
    }

    #[test]
    fn it_is_shown_as_the_number() {
        assert_eq!(Generation(12).to_string(), "12");
    }
}

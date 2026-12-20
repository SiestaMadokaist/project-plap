//! Money that knows its currency, so a dollar cannot be added to a rupiah, or turned into one
//! without saying at what rate.
//!
//! The currency is a **type** (`Amount<Usd>`), not a field: the currencies are fixed where this is
//! used (AWS bills in USD, Indodax quotes IDR), so mixing them is a compile error and not a check.
//! There is no registry of currencies and no conversion chain: two markers, `Usd` and `Idr`, and a
//! third is a new `impl Currency`.
//!
//! **Amounts are `f64` and for display.** What is strict is the unit, not the precision: a cent of
//! rounding is accepted, and this is not a ledger.
//!
//! **On the wire** both types carry their currency (`{"currency":"USD","amount":12.3}`), and what
//! is read must say the one the type expects. A file kept in another shape or another currency
//! fails to read, and is not shown as numbers of an unknown unit.

use std::{iter::Sum, marker::PhantomData, ops::Add};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::types::unit::{Multiplier, Percent};

/// A kind of money. Only the markers below implement it.
pub trait Currency: Copy + std::fmt::Debug + PartialEq + 'static {
    /// ISO 4217: what the wire says.
    const CODE: &'static str;
    /// Digits after the point in everyday use: 2 for dollars, 0 for rupiah. What `rounded` rounds to.
    const DECIMALS: u32;
}

/// US dollars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usd;
impl Currency for Usd {
    const CODE: &'static str = "USD";
    const DECIMALS: u32 = 2;
}

/// Indonesian rupiah.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Idr;
impl Currency for Idr {
    const CODE: &'static str = "IDR";
    const DECIMALS: u32 = 0;
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MoneyError {
    /// NaN or infinity: not an amount, and not a rate
    #[error("not a finite number: {0}")]
    NotFinite(f64),
    /// a rate of 0 would turn every figure to nothing, and a negative one is nonsense
    #[error("a rate must be above zero: {0}")]
    NotPositive(f64),
    /// read as `found`, where `expected` was asked for
    #[error("expected {expected}, found {found}")]
    WrongCurrency {
        expected: &'static str,
        found: String,
    },
}

/// What an [`Amount`] is on the wire.
#[derive(Serialize, Deserialize)]
struct AmountWire {
    currency: String,
    amount: f64,
}

/// What a [`Rate`] is on the wire.
#[derive(Serialize, Deserialize)]
struct RateWire {
    base: String,
    quote: String,
    per_base: f64,
}

/// An amount of `C`. **May be negative** (AWS gives credits and refunds back as negative days), and
/// is always finite: `new` is the only way in, and it refuses NaN and infinity.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Amount<C: Currency> {
    amount: f64,
    _currency: PhantomData<C>,
}

impl<C: Currency> Amount<C> {
    pub fn new(amount: f64) -> Result<Self, MoneyError> {
        if !amount.is_finite() {
            return Err(MoneyError::NotFinite(amount));
        }
        Ok(Self {
            amount,
            _currency: PhantomData,
        })
    }

    pub fn zero() -> Self {
        Self {
            amount: 0.0,
            _currency: PhantomData,
        }
    }

    /// the number, in units of `C` (dollars, not cents)
    pub fn get(self) -> f64 {
        self.amount
    }

    /// `rate` of the way up: `Amount::<Usd>::new(100.0)` taxed at `Percent(12.0)` is 112. The
    /// tax is a percent of the amount, added to it; it is not a rate of exchange.
    pub fn plus(self, tax: Percent) -> Self {
        self.scaled(Multiplier(1.0 + Multiplier::from(tax).0))
    }

    /// times `by`: `Multiplier(31.0)` is thirty-one of it
    pub fn scaled(self, by: Multiplier) -> Self {
        Self {
            amount: self.amount * by.0,
            _currency: PhantomData,
        }
    }

    /// one `n`th of it, e.g. the average of `n` days. `n` is not 0 (checked by the caller: this
    /// would be infinity, which `Amount` cannot hold, so it panics).
    pub fn per(self, n: u32) -> Self {
        assert!(n != 0, "an amount cannot be divided among 0");
        Self {
            amount: self.amount / f64::from(n),
            _currency: PhantomData,
        }
    }

    /// worth the same in `Q`, at `rate` (how many `Q` one `C` buys)
    pub fn convert<Q: Currency>(self, rate: Rate<C, Q>) -> Amount<Q> {
        Amount {
            amount: self.amount * rate.per_base,
            _currency: PhantomData,
        }
    }

    /// whole units of `C`, rounded to the nearest (halves away from zero): what rupiah are shown as.
    /// Not `DECIMALS`-aware: it is the whole-unit figure, for the currencies shown that way.
    pub fn rounded(self) -> i64 {
        self.amount.round() as i64
    }
}

/// Only the same currency adds up: `Amount<Usd> + Amount<Idr>` does not compile.
impl<C: Currency> Add for Amount<C> {
    type Output = Amount<C>;
    fn add(self, other: Self) -> Self::Output {
        Self {
            amount: self.amount + other.amount,
            _currency: PhantomData,
        }
    }
}

impl<C: Currency> Sum for Amount<C> {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::zero(), |sum, one| sum + one)
    }
}

impl<C: Currency> Serialize for Amount<C> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        AmountWire {
            currency: C::CODE.to_string(),
            amount: self.amount,
        }
        .serialize(serializer)
    }
}

impl<'de, C: Currency> Deserialize<'de> for Amount<C> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = AmountWire::deserialize(deserializer)?;
        if wire.currency != C::CODE {
            return Err(serde::de::Error::custom(MoneyError::WrongCurrency {
                expected: C::CODE,
                found: wire.currency,
            }));
        }
        Self::new(wire.amount).map_err(serde::de::Error::custom)
    }
}

/// How many `Quote` one `Base` buys, as the pair is written in FX: USDT/IDR is `Rate<Usd, Idr>`,
/// about 18475. **Above zero and finite**: `new` is the only way in, so a rate that would turn every
/// figure to nothing cannot exist as a value, and nothing that makes one has to remember to check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rate<Base: Currency, Quote: Currency> {
    per_base: f64,
    _pair: PhantomData<(Base, Quote)>,
}

impl<B: Currency, Q: Currency> Rate<B, Q> {
    pub fn new(per_base: f64) -> Result<Self, MoneyError> {
        if !per_base.is_finite() {
            return Err(MoneyError::NotFinite(per_base));
        }
        if per_base <= 0.0 {
            return Err(MoneyError::NotPositive(per_base));
        }
        Ok(Self {
            per_base,
            _pair: PhantomData,
        })
    }

    /// `Quote` per one `Base`
    pub fn get(self) -> f64 {
        self.per_base
    }

    /// the same pair the other way round: how many `Base` one `Quote` buys
    pub fn inverse(self) -> Rate<Q, B> {
        Rate {
            per_base: 1.0 / self.per_base,
            _pair: PhantomData,
        }
    }
}

impl<B: Currency, Q: Currency> Serialize for Rate<B, Q> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RateWire {
            base: B::CODE.to_string(),
            quote: Q::CODE.to_string(),
            per_base: self.per_base,
        }
        .serialize(serializer)
    }
}

impl<'de, B: Currency, Q: Currency> Deserialize<'de> for Rate<B, Q> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = RateWire::deserialize(deserializer)?;
        for (expected, found) in [(B::CODE, wire.base), (Q::CODE, wire.quote)] {
            if found != expected {
                return Err(serde::de::Error::custom(MoneyError::WrongCurrency {
                    expected,
                    found,
                }));
            }
        }
        Self::new(wire.per_base).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(n: f64) -> Amount<Usd> {
        Amount::new(n).unwrap()
    }

    #[test]
    fn an_amount_is_finite_and_may_be_negative() {
        assert_eq!(usd(-3.5).get(), -3.5);
        assert!(matches!(
            Amount::<Usd>::new(f64::NAN),
            Err(MoneyError::NotFinite(_))
        ));
        assert!(matches!(
            Amount::<Usd>::new(f64::INFINITY),
            Err(MoneyError::NotFinite(_))
        ));
    }

    #[test]
    fn a_rate_is_above_zero_and_finite() {
        assert!(Rate::<Usd, Idr>::new(18_475.0).is_ok());
        assert!(matches!(
            Rate::<Usd, Idr>::new(0.0),
            Err(MoneyError::NotPositive(_))
        ));
        assert!(matches!(
            Rate::<Usd, Idr>::new(-1.0),
            Err(MoneyError::NotPositive(_))
        ));
        assert!(matches!(
            Rate::<Usd, Idr>::new(f64::NAN),
            Err(MoneyError::NotFinite(_))
        ));
    }

    #[test]
    fn twelve_percent_on_a_hundred_is_a_hundred_and_twelve() {
        let taxed = usd(100.0).plus(Percent(12.0));
        assert!((taxed.get() - 112.0).abs() < 1e-9);
        assert_eq!(usd(100.0).plus(Percent(0.0)), usd(100.0));
    }

    #[test]
    fn scaling_and_averaging() {
        assert_eq!(usd(11.0).scaled(Multiplier(31.0)), usd(341.0));
        assert_eq!(usd(22.0).per(2), usd(11.0));
    }

    #[test]
    #[should_panic]
    fn an_average_of_no_days_is_a_bug_and_panics() {
        usd(1.0).per(0);
    }

    #[test]
    fn amounts_of_one_currency_add_and_sum() {
        assert_eq!(usd(1.5) + usd(2.0), usd(3.5));
        assert_eq!(
            [usd(1.0), usd(2.0), usd(3.0)]
                .into_iter()
                .sum::<Amount<Usd>>(),
            usd(6.0)
        );
        assert_eq!(
            Vec::<Amount<Usd>>::new().into_iter().sum::<Amount<Usd>>(),
            Amount::zero()
        );
    }

    #[test]
    fn a_conversion_multiplies_by_the_rate_and_goes_to_the_quote_currency() {
        let rate = Rate::<Usd, Idr>::new(16_000.0).unwrap();
        let idr: Amount<Idr> = usd(2.5).convert(rate);
        assert_eq!(idr.get(), 40_000.0);
        assert_eq!(idr.rounded(), 40_000);
    }

    #[test]
    fn an_inverse_rate_converts_back() {
        let rate = Rate::<Usd, Idr>::new(16_000.0).unwrap();
        let back: Amount<Usd> = usd(2.5).convert(rate).convert(rate.inverse());
        assert!((back.get() - 2.5).abs() < 1e-9);
    }

    #[test]
    fn rounding_goes_to_the_nearest_whole_unit() {
        assert_eq!(Amount::<Idr>::new(1_234.5).unwrap().rounded(), 1_235);
        assert_eq!(Amount::<Idr>::new(1_234.4).unwrap().rounded(), 1_234);
        assert_eq!(Amount::<Idr>::new(-1_234.5).unwrap().rounded(), -1_235);
    }

    #[test]
    fn on_the_wire_an_amount_says_its_currency() {
        let json = serde_json::to_value(usd(12.3)).unwrap();
        assert_eq!(json, serde_json::json!({"currency": "USD", "amount": 12.3}));
        let back: Amount<Usd> = serde_json::from_value(json).unwrap();
        assert_eq!(back, usd(12.3));
    }

    #[test]
    fn an_amount_read_as_another_currency_is_refused() {
        let json = serde_json::json!({"currency": "IDR", "amount": 12.3});
        assert!(serde_json::from_value::<Amount<Usd>>(json).is_err());
        // and a bare number, the shape of before currencies, is not an amount either
        assert!(serde_json::from_value::<Amount<Usd>>(serde_json::json!(12.3)).is_err());
    }

    #[test]
    fn on_the_wire_a_rate_says_its_pair_and_a_bad_one_is_refused() {
        let rate = Rate::<Usd, Idr>::new(18_475.0).unwrap();
        let json = serde_json::to_value(rate).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"base": "USD", "quote": "IDR", "per_base": 18475.0})
        );
        assert_eq!(
            serde_json::from_value::<Rate<Usd, Idr>>(json.clone()).unwrap(),
            rate
        );
        // the pair the other way round is not this one, and a rate of 0 is not a rate
        assert!(serde_json::from_value::<Rate<Idr, Usd>>(json).is_err());
        let zero = serde_json::json!({"base": "USD", "quote": "IDR", "per_base": 0.0});
        assert!(serde_json::from_value::<Rate<Usd, Idr>>(zero).is_err());
    }
}

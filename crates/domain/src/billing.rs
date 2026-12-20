//! The month's AWS bill (EC2 and everything else on the account: it is the whole account's), as
//! the owner's dashboard shows it. See `planning/todo.md`, "Monthly bill".
//!
//! Everything here is pure. Where the figures come from (Cost Explorer), how they are kept (one
//! file in S3, see [`COST_FILE`]) and when they are asked for again is the usecase's.
//!
//! **Money is `pkg::types::money`**: `Amount<Usd>`, `Amount<Idr>`, `Rate<Usd, Idr>`. The currency
//! is in the type, so the bill cannot add a dollar to a rupiah, or turn one into the other without
//! a rate. Amounts are `f64` and for display: nothing here is a ledger.
//!
//! **All dates are UTC**, the way AWS bills.

use chrono::{Datelike, Months, NaiveDate};
use pkg::types::{
    money::{Amount, Idr, Rate, Usd},
    time::{Second, Timestamp},
    unit::{Multiplier, Percent},
};
use serde::{Deserialize, Serialize};

/// The file the figures are kept in, below the billing folder (`BILLING_ROOTDIR`). `-ec2` because
/// that is the bill of what is on AWS: dash, if it is ever added, gets a file and a source of its
/// own (no enum for it before then).
pub const COST_FILE: &str = "cost-ec2.json";

/// How long a snapshot is served without asking Cost Explorer again. Each request to it is
/// charged, so this is the cost control: raising it saves money, lowering it costs money.
pub const MAX_AGE: Second = Second(24 * 60 * 60);

/// What one day cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyCost {
    pub date: NaiveDate,
    pub usd: Amount<Usd>,
    /// Cost Explorer's own flag (`Estimated`): the day's figure is not final, so it is still
    /// being added to. The last day or two are, because AWS's data lags.
    pub estimated: bool,
}

/// How many rupiah one US dollar is worth, and when that was asked. Taken from Indodax's USDT/IDR
/// ticker, USDT standing for USD: a small gap from the real rate is accepted, it is only shown.
/// `fetched_at` is **our** clock, not Indodax's (its `server_time` is in seconds where its docs
/// say milliseconds).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IdrRate {
    pub rate: Rate<Usd, Idr>,
    pub fetched_at: Timestamp,
}

/// What `cost-ec2.json` holds: the month so far, as Cost Explorer said it when it was last asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostSnapshot {
    /// when Cost Explorer was asked (our clock). Staleness is this and not the object's own date.
    pub fetched_at: Timestamp,
    /// one entry per day of the month so far, the first of the month first
    pub days: Vec<DailyCost>,
    /// `None` when no rate could be had on the run that made this
    #[serde(default)]
    pub rate: Option<IdrRate>,
}

impl CostSnapshot {
    /// Whether it may be served without asking again: under [`MAX_AGE`] old **and** of the month
    /// `now` is in (a file from the last day of a month is under a day old on the 1st, and says
    /// nothing about the new month).
    pub fn is_fresh(&self, now: Timestamp) -> bool {
        let young = now.0 - self.fetched_at.0 < MAX_AGE.0;
        let (Some(first), Some(now)) = (self.days.first(), now.utc()) else {
            // no day says which month it is of, or `now` is out of range: nothing to serve
            return false;
        };
        young && (first.date.year(), first.date.month()) == (now.year(), now.month())
    }

    /// The month so far: every day, the estimated ones too.
    pub fn current(&self) -> Amount<Usd> {
        self.days.iter().map(|day| day.usd).sum()
    }

    /// The month's end, linearly: the average of the days **before the day it was fetched** (UTC)
    /// times the days in the month. The fetch day is still being added to, so it is left out; every
    /// day before it is taken as it is (Cost Explorer's own `estimated` flag is **not** used: it
    /// marks the whole open month, so it would leave nothing). Fetched on the 2nd, the 1st alone
    /// is scaled up; on the 5th, the 1st to the 4th. `None` on the 1st (no day before), or if
    /// there are no days: the page says there is not enough yet.
    ///
    /// There is no hourly step: it moves once a day, when a day is added to what it averages.
    pub fn estimate(&self) -> Option<Amount<Usd>> {
        let first = self.days.first()?;
        let today = self.fetched_at.utc()?.date_naive();
        let before: Vec<Amount<Usd>> = self
            .days
            .iter()
            .filter(|day| day.date < today)
            .map(|day| day.usd)
            .collect();
        if before.is_empty() {
            return None;
        }
        let per_day = before
            .iter()
            .copied()
            .sum::<Amount<Usd>>()
            .per(before.len() as u32);
        Some(per_day.scaled(Multiplier(f64::from(days_in_month(first.date)))))
    }
}

/// A figure in dollars, and in rupiah when a rate is known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Priced {
    pub usd: Amount<Usd>,
    /// converted at the bill's rate; `None` when no rate was had
    pub idr: Option<Amount<Idr>>,
}

impl Priced {
    /// `usd`, and in rupiah at `rate` if there is one.
    pub fn at(usd: Amount<Usd>, rate: Option<&IdrRate>) -> Self {
        Self {
            usd,
            idr: rate.map(|rate| usd.convert(rate.rate)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyPriced {
    pub date: NaiveDate,
    pub priced: Priced,
    /// see [`DailyCost::estimated`]: shown as still being added to
    pub estimated: bool,
}

/// What the dashboard shows. Everything in it is derived from one snapshot, so it is as old as
/// the snapshot (`fetched_at`), never mixed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bill {
    /// `YYYY-MM`
    pub month: String,
    /// when the figures were asked of Cost Explorer: always sent, so the page says "as of ..."
    pub fetched_at: Timestamp,
    /// **Set when the figures are old and could not be renewed**, with why: the page shows them
    /// and says they are stale. `None` is a snapshot under a day old, or one just made.
    pub stale: Option<String>,
    /// the month so far
    pub current: Priced,
    /// the month's end; `None` on the 1st, when no day is before the fetch day (see [`CostSnapshot::estimate`])
    pub estimate: Option<Priced>,
    /// `estimate` plus `tax`
    pub estimate_with_tax: Option<Priced>,
    /// the tax the above was made with: `Percent(12.0)` is 12%
    pub tax: Percent,
    pub daily: Vec<DailyPriced>,
    /// the rate the rupiah figures used, with its date, so the page can show it
    pub rate: Option<IdrRate>,
}

/// The bill a snapshot says. `stale` is why it could not be renewed, if it is old and that is the
/// case; the snapshot's own age is not judged here (`is_fresh` is). The tax is added to the
/// estimate in dollars and then converted, so the rupiah figures are the dollar ones at one rate.
pub fn bill_of(snapshot: &CostSnapshot, tax: Percent, stale: Option<String>) -> Bill {
    let rate = snapshot.rate.as_ref();
    let estimate = snapshot.estimate();
    Bill {
        month: snapshot
            .days
            .first()
            .map(|day| day.date.format("%Y-%m").to_string())
            .unwrap_or_default(),
        fetched_at: snapshot.fetched_at,
        stale,
        current: Priced::at(snapshot.current(), rate),
        estimate: estimate.map(|usd| Priced::at(usd, rate)),
        estimate_with_tax: estimate.map(|usd| Priced::at(usd.plus(tax), rate)),
        tax,
        daily: snapshot
            .days
            .iter()
            .map(|day| DailyPriced {
                date: day.date,
                priced: Priced::at(day.usd, rate),
                estimated: day.estimated,
            })
            .collect(),
        rate: snapshot.rate,
    }
}

/// how many days the month of `date` has
fn days_in_month(date: NaiveDate) -> u32 {
    let first = date.with_day(1).unwrap_or(date);
    let next = first.checked_add_months(Months::new(1)).unwrap_or(first);
    (next - first).num_days() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(n: f64) -> Amount<Usd> {
        Amount::new(n).unwrap()
    }

    fn day(d: u32, amount: f64, estimated: bool) -> DailyCost {
        DailyCost {
            date: NaiveDate::from_ymd_opt(2026, 12, d).unwrap(),
            usd: usd(amount),
            estimated,
        }
    }

    /// 2026-12-20 12:00 UTC
    const NOON: Timestamp = Timestamp(1_797_768_000);
    const HOUR: i64 = 3_600;

    fn snapshot(fetched_at: Timestamp, days: Vec<DailyCost>) -> CostSnapshot {
        CostSnapshot {
            fetched_at,
            days,
            rate: None,
        }
    }

    fn near(a: Amount<Usd>, b: f64) -> bool {
        (a.get() - b).abs() < 1e-9
    }

    #[test]
    fn the_current_bill_is_every_day_so_far_the_unfinished_one_too() {
        let s = snapshot(
            NOON,
            vec![day(1, 10.0, false), day(2, 12.0, false), day(3, 3.0, true)],
        );
        assert_eq!(s.current(), usd(25.0));
    }

    /// 2026-12-03 12:00 UTC
    const THIRD: Timestamp = Timestamp(1_796_299_200);
    /// 2026-12-01 12:00 UTC
    const FIRST: Timestamp = Timestamp(1_796_126_400);

    #[test]
    fn the_estimate_is_the_average_day_before_the_fetch_day_times_the_days_in_the_month() {
        // fetched on the 3rd: the 1st and 2nd average 11, the 3rd (still being added to) is left
        // out; december has 31 days
        let s = snapshot(
            THIRD,
            vec![day(1, 10.0, true), day(2, 12.0, true), day(3, 3.0, true)],
        );
        assert!(near(s.estimate().unwrap(), 11.0 * 31.0));
    }

    #[test]
    fn fetched_on_the_second_the_first_alone_is_scaled_up() {
        let second = Timestamp(THIRD.0 - 86_400);
        let s = snapshot(second, vec![day(1, 10.0, true), day(2, 3.0, true)]);
        assert!(near(s.estimate().unwrap(), 10.0 * 31.0));
    }

    #[test]
    fn the_estimated_flag_is_not_what_decides() {
        // all flagged, as Cost Explorer does for the open month: the days before are still used
        let s = snapshot(THIRD, vec![day(1, 10.0, true), day(2, 10.0, true)]);
        assert!(near(s.estimate().unwrap(), 10.0 * 31.0));
    }

    #[test]
    fn there_is_no_estimate_on_the_first_or_without_days() {
        assert_eq!(snapshot(FIRST, vec![day(1, 3.0, true)]).estimate(), None);
        assert_eq!(snapshot(NOON, vec![]).estimate(), None);
    }

    #[test]
    fn a_snapshot_is_fresh_for_a_day_and_not_a_second_more() {
        let s = snapshot(NOON, vec![day(20, 1.0, true)]);
        assert!(s.is_fresh(Timestamp(NOON.0 + 23 * HOUR)));
        assert!(!s.is_fresh(Timestamp(NOON.0 + 24 * HOUR)));
    }

    #[test]
    fn a_snapshot_of_last_month_is_stale_however_young() {
        // made at 23:00 on 2026-12-31, looked at 01:00 on 2027-01-01
        let made = Timestamp(1_798_758_000);
        let s = snapshot(made, vec![day(31, 1.0, true)]);
        assert!(!s.is_fresh(Timestamp(made.0 + 2 * HOUR)));
    }

    #[test]
    fn a_figure_is_priced_in_rupiah_only_when_there_is_a_rate() {
        let rate = IdrRate {
            rate: Rate::new(16_000.0).unwrap(),
            fetched_at: NOON,
        };
        assert_eq!(
            Priced::at(usd(2.0), Some(&rate)).idr.unwrap().rounded(),
            32_000
        );
        assert_eq!(Priced::at(usd(2.0), None).idr, None);
    }

    #[test]
    fn the_bill_says_every_figure_in_rupiah_when_there_is_a_rate() {
        let mut s = snapshot(NOON, vec![day(1, 10.0, false), day(2, 10.0, false)]);
        s.rate = Some(IdrRate {
            rate: Rate::new(16_000.0).unwrap(),
            fetched_at: NOON,
        });
        let bill = bill_of(&s, Percent(12.0), None);
        assert_eq!(bill.month, "2026-12");
        assert_eq!(bill.current.idr.unwrap().rounded(), 320_000);
        assert_eq!(bill.daily.len(), 2);
        assert!(near(bill.estimate.unwrap().usd, 10.0 * 31.0));
        assert!(near(
            bill.estimate_with_tax.unwrap().usd,
            10.0 * 31.0 * 1.12
        ));
        assert_eq!(bill.tax, Percent(12.0));
        assert_eq!(bill.stale, None);
    }

    #[test]
    fn without_a_rate_there_are_dollars_only_and_a_stale_bill_says_why() {
        let s = snapshot(NOON, vec![day(1, 10.0, false)]);
        let bill = bill_of(&s, Percent(12.0), Some("Cost Explorer: timed out".into()));
        assert_eq!(bill.current.idr, None);
        assert_eq!(bill.stale.as_deref(), Some("Cost Explorer: timed out"));
        assert_eq!(bill.fetched_at, NOON);
    }
}

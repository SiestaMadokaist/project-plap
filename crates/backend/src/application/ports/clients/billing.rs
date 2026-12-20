use domain::{
    billing::{DailyCost, IdrRate},
    errors::DomainError,
};
use pkg::types::time::Timestamp;

/// Where the account's costs are asked from (AWS Cost Explorer). **Every call is charged** (a few
/// cents), which is why the usecase keeps the answer for a day: nothing may call this to "just
/// check".
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait CostClient {
    /// One entry per day of the month `now` is in, the first of the month first, up to and
    /// including today (UTC): the whole account's unblended cost in USD, with Cost Explorer's own
    /// `Estimated` flag of each day. A day with no cost is there, as zero. One request, however many
    /// days.
    ///
    /// Fails (`Disconnected`, `ApiError`) rather than answering with a shorter list: a month
    /// missing its first days would be taken for a cheap one.
    async fn month_to_date(&self, now: Timestamp) -> Result<Vec<DailyCost>, DomainError>;
}

/// Where the rupiah rate is asked from (Indodax's public USDT/IDR ticker). Free, no key, and not
/// worth failing a refresh for: the usecase goes on without it.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait RateClient {
    /// The last price of USDT in IDR, stamped with `now`. Fails when what came back is not a
    /// number `Rate::new` takes (not finite, or not above zero): a rate of 0 would turn every figure
    /// to nothing, and the type refuses it, so it is the adapter's error and not a rate.
    async fn usd_idr(&self, now: Timestamp) -> Result<IdrRate, DomainError>;
}

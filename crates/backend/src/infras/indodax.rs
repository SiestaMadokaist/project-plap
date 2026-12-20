use domain::{billing::IdrRate, errors::DomainError};
use pkg::types::{strings::URL, time::Timestamp};

use crate::application::ports::clients::billing::RateClient;

/// The id of an Indodax market, as `/api/pairs` lists it (its `id`, e.g. `usdtidr`, and not its
/// `ticker_id`, `usdt_idr`). **Config, not code** (`BILLING_RATE_PAIR`): Indodax has renamed pairs
/// before, and a rename must be an env change and not a deploy of new code.
///
/// What is kept goes into a URL path, so `new` only takes lowercase letters and digits: nothing
/// that could add a path or a query.
#[derive(Debug, Clone, PartialEq)]
pub struct IndodaxPair(String);

/// what `BILLING_RATE_PAIR` is when not set
pub const DEFAULT_RATE_PAIR: &str = "usdtidr";

impl IndodaxPair {
    pub fn new(_id: &str) -> Result<Self, DomainError> {
        todo!("billing: non-empty, only a-z and 0-9; anything else is an error naming the value")
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Indodax's public API (no key; 180 requests a minute, of which this makes one a day). The ticker
/// of the configured pair (USDT/IDR: `usdtidr`): `GET {base}/api/ticker/{pair}` answers
/// `{"ticker":{"last":"18475", ...}}`, `last` a string. Its `server_time` is in seconds where the
/// docs say milliseconds, so it is not used.
///
/// **A pair that no longer exists must not look like a rate of nothing.** Indodax answers an
/// unknown pair with a body that has no `ticker` (an error object, possibly with HTTP 200): that is
/// an error naming the pair, and not a parse that "worked". The rate is best effort, so the bill
/// would otherwise lose its rupiah figures with nothing saying why: the usecase logs the
/// error, and the error says which pair to look at in `/api/pairs`.
pub struct IndodaxRates {
    #[allow(dead_code)] // skeleton: nothing reads them until the impl is written
    client: reqwest::Client,
    #[allow(dead_code)]
    base: URL,
    #[allow(dead_code)]
    pair: IndodaxPair,
}

impl IndodaxRates {
    /// `base` is `https://indodax.com`; a parameter so a test can point it elsewhere.
    pub fn new(_client: reqwest::Client, _base: URL, _pair: IndodaxPair) -> Self {
        todo!("billing: keep them")
    }
}

impl RateClient for IndodaxRates {
    async fn usd_idr(&self, _now: Timestamp) -> Result<IdrRate, DomainError> {
        todo!("billing: GET /api/ticker/<pair>, no `ticker` in the answer is an error naming the pair, ticker.last parsed, then Rate::new (which refuses what is not a rate)")
    }
}

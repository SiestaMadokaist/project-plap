use domain::{billing::IdrRate, errors::DomainError};
use pkg::types::{
    money::{Idr, Rate, Usd},
    strings::URL,
    time::Timestamp,
};
use serde_json::Value;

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
    pub fn new(id: &str) -> Result<Self, DomainError> {
        let plain = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        if !plain {
            return Err(DomainError::ValidationError(format!(
                "an Indodax pair is lowercase letters and digits only, got {id:?}"
            )));
        }
        Ok(Self(id.to_string()))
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
#[derive(Debug)]
pub struct IndodaxRates {
    client: reqwest::Client,
    base: URL,
    pair: IndodaxPair,
}

impl IndodaxRates {
    /// `base` is `https://indodax.com`; a parameter so a test can point it elsewhere.
    pub fn new(client: reqwest::Client, base: URL, pair: IndodaxPair) -> Self {
        Self {
            client,
            base: URL(base.0.trim_end_matches('/').to_string()),
            pair,
        }
    }
}

impl RateClient for IndodaxRates {
    async fn usd_idr(&self, now: Timestamp) -> Result<IdrRate, DomainError> {
        let pair = self.pair.as_str();
        let unreachable = |e: reqwest::Error| {
            DomainError::HttpConnectionFailed(format!("indodax: {}", e.without_url()))
        };
        let response = self
            .client
            .get(self.base.e(&format!("/api/ticker/{pair}")).0)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        let text = response.text().await.map_err(unreachable)?;
        // an unknown pair may well be answered with a 200 and an error object: what matters is
        // whether there is a ticker
        let ticker = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|body| body.get("ticker").cloned())
            .ok_or_else(|| {
                DomainError::ApiError(format!(
                    "indodax has no ticker for {pair:?} (HTTP {status}): look at /api/pairs for its id"
                ))
            })?;
        // `last` is a string of a number; a bare number is taken too
        let last = match &ticker["last"] {
            Value::String(s) => s.trim().parse::<f64>().ok(),
            Value::Number(n) => n.as_f64(),
            _ => None,
        }
        .ok_or_else(|| {
            DomainError::ApiError(format!("indodax's ticker of {pair:?} has no usable `last`"))
        })?;
        let rate = Rate::<Usd, Idr>::new(last)
            .map_err(|e| DomainError::ApiError(format!("indodax's rate of {pair:?}: {e}")))?;
        // the date is our clock: Indodax's `server_time` is not in the unit its docs say
        Ok(IdrRate {
            rate,
            fetched_at: now,
        })
    }
}

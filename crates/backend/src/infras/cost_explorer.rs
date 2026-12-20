use aws_sdk_costexplorer::{
    error::DisplayErrorContext,
    types::{DateInterval, Granularity},
};
use chrono::{Datelike, Days, NaiveDate};
use domain::{billing::DailyCost, errors::DomainError};
use pkg::types::{money::Amount, time::Timestamp, unit::Percent};

use crate::{
    application::ports::clients::billing::CostClient,
    infras::indodax::{IndodaxPair, DEFAULT_RATE_PAIR},
};

/// AWS Cost Explorer. **Its endpoint exists only in `us-east-1`**: the client must be made for
/// that region (`BILLING_REGION`, checked when the env is read). The api's role needs
/// `ce:GetCostAndUsage` (no resource-level grant exists for it).
///
/// `GetCostAndUsage` over the month so far, `DAILY`, metric `UnblendedCost`, no filter and no
/// grouping (the whole account). The SDK's `ResultsByTime[].Estimated` is the day's `estimated`;
/// `Total["UnblendedCost"].Amount` is a string of dollars. Unknown, to check in the SDK
/// reference: whether a day with no cost is listed (the contract says it is, as zero), and the
/// time zone of a day (UTC, assumed).
#[derive(Debug)]
pub struct AwsCostExplorer {
    client: aws_sdk_costexplorer::Client,
}

impl AwsCostExplorer {
    pub fn new(client: aws_sdk_costexplorer::Client) -> Self {
        Self { client }
    }
}

impl CostClient for AwsCostExplorer {
    async fn month_to_date(&self, now: Timestamp) -> Result<Vec<DailyCost>, DomainError> {
        let bad = |what: String| DomainError::ApiError(format!("Cost Explorer: {what}"));
        let today = now
            .utc()
            .ok_or_else(|| bad(format!("{now:?} is not a date")))?
            .date_naive();
        let first = today.with_day(1).unwrap_or(today);
        // the end is exclusive: tomorrow, to have today
        let end = today
            .checked_add_days(Days::new(1))
            .ok_or_else(|| bad("no tomorrow".into()))?;
        let period = DateInterval::builder()
            .start(first.format("%Y-%m-%d").to_string())
            .end(end.format("%Y-%m-%d").to_string())
            .build()
            .map_err(|e| bad(e.to_string()))?;
        // one request, and it is charged: nothing here retries
        let out = self
            .client
            .get_cost_and_usage()
            .time_period(period)
            .granularity(Granularity::Daily)
            .metrics("UnblendedCost")
            .send()
            .await
            .map_err(|e| DomainError::HttpConnectionFailed(DisplayErrorContext(&e).to_string()))?;
        if out.next_page_token().is_some() {
            // a month of days is one page: a second one is not what was asked, and a shorter
            // list must not pass for the month
            return Err(bad("the month came in more than one page".into()));
        }
        let mut days = Vec::new();
        for result in out.results_by_time() {
            let start = result
                .time_period()
                .map(|p| p.start())
                .ok_or_else(|| bad("a day with no period".into()))?;
            let date = NaiveDate::parse_from_str(start, "%Y-%m-%d")
                .map_err(|e| bad(format!("a day named {start:?}: {e}")))?;
            let amount = result
                .total()
                .and_then(|total| total.get("UnblendedCost"))
                .and_then(|metric| metric.amount())
                .ok_or_else(|| bad(format!("{date} has no UnblendedCost")))?;
            let usd = amount
                .parse::<f64>()
                .map_err(|e| bad(format!("{date}: {amount:?}: {e}")))
                .and_then(|n| Amount::new(n).map_err(|e| bad(format!("{date}: {e}"))))?;
            days.push(DailyCost {
                date,
                usd,
                estimated: result.estimated(),
            });
        }
        // a month missing its first days would be taken for a cheap one
        if days.first().map(|d| d.date) != Some(first) {
            return Err(bad(format!("the month does not start at {first}")));
        }
        Ok(days)
    }
}

/// The only region Cost Explorer's endpoint is in, and so the only one `BILLING_REGION` may be.
pub const BILLING_REGION: &str = "us-east-1";

/// The `BILLING_*` env of the api. Not read by `ApiEnv::from_env` yet: wiring it is a step in
/// `planning/billing.md` (a `todo!` there would stop the api from starting).
#[derive(Debug, Clone, PartialEq)]
pub struct BillingEnv {
    /// `BILLING_REGION`: must be [`BILLING_REGION`], because that is where Cost Explorer is (the
    /// bucket is there too: `example-models-bucket`)
    pub region: String,
    /// `BILLING_BUCKET`, e.g. `example-models-bucket`
    pub bucket: String,
    /// `BILLING_ROOTDIR`, e.g. `cost-explorers/`: `domain::billing::COST_FILE` is kept below it
    pub rootdir: String,
    /// `BILLING_TAX_PERCENT`, e.g. `12`, which is `Percent(12.0)`, 12%: not negative
    pub tax: Percent,
    /// `BILLING_RATE_PAIR`: the Indodax market the rupiah rate is taken from. Optional, and
    /// `usdtidr` when not set. It is config because Indodax has renamed pairs before.
    pub rate_pair: IndodaxPair,
}

impl BillingEnv {
    /// From the five values; `None` for the first four is "not set" (the fifth has a default,
    /// `indodax::DEFAULT_RATE_PAIR`). **Panics, as `ApiEnv::from_env` does** (it
    /// runs in `SANITY_RUN`, before the api is zipped, so a wrong value stops `make api-deploy`
    /// and not the first request): a region other than `us-east-1`, an empty bucket, a tax that is
    /// not a number or is negative, a pair that is not an `IndodaxPair`.
    pub fn from_vars(
        region: Option<String>,
        bucket: Option<String>,
        rootdir: Option<String>,
        tax: Option<String>,
        rate_pair: Option<String>,
    ) -> Self {
        let region = region.expect("BILLING_REGION must be set");
        assert!(
            region == BILLING_REGION,
            "BILLING_REGION must be {BILLING_REGION}, because Cost Explorer is only there, got {region:?}"
        );
        let bucket = bucket
            .filter(|b| !b.is_empty())
            .expect("BILLING_BUCKET must be set and not empty");
        let mut rootdir = rootdir.expect("BILLING_ROOTDIR must be set");
        // the file name is added to it as it is: `cost-explorers` would be `cost-explorerscost-ec2.json`
        if !rootdir.is_empty() && !rootdir.ends_with('/') {
            rootdir.push('/');
        }
        let tax = tax.expect("BILLING_TAX_PERCENT must be set");
        let tax = tax
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .unwrap_or_else(|| {
                panic!("BILLING_TAX_PERCENT must be a number, not negative, got {tax:?}")
            });
        let rate_pair = rate_pair.unwrap_or_else(|| DEFAULT_RATE_PAIR.to_string());
        let rate_pair = IndodaxPair::new(&rate_pair)
            .unwrap_or_else(|e| panic!("BILLING_RATE_PAIR is not an Indodax pair: {e}"));
        Self {
            region,
            bucket,
            rootdir,
            tax: Percent(tax),
            rate_pair,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(region: &str, tax: &str) -> BillingEnv {
        BillingEnv::from_vars(
            Some(region.into()),
            Some("example-models-bucket".into()),
            Some("cost-explorers/".into()),
            Some(tax.into()),
            None,
        )
    }

    #[test]
    fn the_four_values_are_kept() {
        let env = vars("us-east-1", "12");
        assert_eq!(env.region, "us-east-1");
        assert_eq!(env.tax, Percent(12.0));
    }

    #[test]
    fn the_rate_pair_is_usdtidr_unless_it_is_set() {
        assert_eq!(vars("us-east-1", "12").rate_pair.as_str(), "usdtidr");
        let set = BillingEnv::from_vars(
            Some("us-east-1".into()),
            Some("b".into()),
            Some("x/".into()),
            Some("12".into()),
            Some("usdtidrt".into()),
        );
        assert_eq!(set.rate_pair.as_str(), "usdtidrt");
    }

    #[test]
    #[should_panic(expected = "BILLING_RATE_PAIR")]
    fn a_pair_that_would_change_the_url_stops_startup() {
        BillingEnv::from_vars(
            Some("us-east-1".into()),
            Some("b".into()),
            Some("x/".into()),
            Some("12".into()),
            Some("usdtidr/../x?y=".into()),
        );
    }

    #[test]
    #[should_panic(expected = "BILLING_REGION")]
    fn a_region_other_than_virginia_stops_startup() {
        vars("ap-southeast-1", "12");
    }

    #[test]
    #[should_panic(expected = "BILLING_TAX_PERCENT")]
    fn a_tax_that_is_not_a_number_stops_startup() {
        vars("us-east-1", "twelve");
    }

    #[test]
    #[should_panic(expected = "BILLING_BUCKET")]
    fn a_missing_bucket_stops_startup() {
        BillingEnv::from_vars(
            Some("us-east-1".into()),
            None,
            Some("x/".into()),
            Some("0".into()),
            None,
        );
    }
}

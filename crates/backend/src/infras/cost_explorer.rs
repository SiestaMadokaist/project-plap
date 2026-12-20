use domain::{billing::DailyCost, errors::DomainError};
use pkg::types::{time::Timestamp, unit::Percent};

use crate::{application::ports::clients::billing::CostClient, infras::indodax::IndodaxPair};

/// AWS Cost Explorer. **Its endpoint exists only in `us-east-1`**: the client must be made for
/// that region (`BILLING_REGION`, checked when the env is read). The api's role needs
/// `ce:GetCostAndUsage` (no resource-level grant exists for it).
///
/// `GetCostAndUsage` over the month so far, `DAILY`, metric `UnblendedCost`, no filter and no
/// grouping (the whole account). The SDK's `ResultsByTime[].Estimated` is the day's `estimated`;
/// `Total["UnblendedCost"].Amount` is a string of dollars. Unknown, to check in the SDK
/// reference: whether a day with no cost is listed (the contract says it is, as zero), and the
/// time zone of a day (UTC, assumed).
pub struct AwsCostExplorer {
    #[allow(dead_code)] // skeleton: nothing reads it until the impl is written
    client: aws_sdk_costexplorer::Client,
}

impl AwsCostExplorer {
    pub fn new(_client: aws_sdk_costexplorer::Client) -> Self {
        todo!("billing: keep the client")
    }
}

impl CostClient for AwsCostExplorer {
    async fn month_to_date(&self, _now: Timestamp) -> Result<Vec<DailyCost>, DomainError> {
        todo!("billing: GetCostAndUsage from the 1st to tomorrow (the end is exclusive), map each day")
    }
}

/// The only region Cost Explorer's endpoint is in, and so the only one `BILLING_REGION` may be.
pub const BILLING_REGION: &str = "us-east-1";

/// The `BILLING_*` env of the api. Not read by `ApiEnv::from_env` yet: wiring it is a step in
/// `planning/billing.md` (a `todo!` there would stop the api from starting).
#[derive(Debug, Clone, PartialEq)]
pub struct BillingEnv {
    /// `BILLING_REGION`: must be [`BILLING_REGION`], because that is where Cost Explorer is (the
    /// bucket is there too: `virginia-ramadoka`)
    pub region: String,
    /// `BILLING_BUCKET`, e.g. `virginia-ramadoka`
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
        _region: Option<String>,
        _bucket: Option<String>,
        _rootdir: Option<String>,
        _tax: Option<String>,
        _rate_pair: Option<String>,
    ) -> Self {
        todo!("billing: validate the five, panic with the variable's name in the message")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(region: &str, tax: &str) -> BillingEnv {
        BillingEnv::from_vars(
            Some(region.into()),
            Some("virginia-ramadoka".into()),
            Some("cost-explorers/".into()),
            Some(tax.into()),
            None,
        )
    }

    #[test]
    #[ignore = "billing: not implemented yet (todo!), see planning/billing.md"]
    fn the_four_values_are_kept() {
        let env = vars("us-east-1", "12");
        assert_eq!(env.region, "us-east-1");
        assert_eq!(env.tax, Percent(12.0));
    }

    #[test]
    #[ignore = "billing: not implemented yet (todo!), see planning/billing.md"]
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
    #[ignore = "billing: not implemented yet (todo!), see planning/billing.md"]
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
    #[ignore = "billing: not implemented yet (todo!), see planning/billing.md"]
    #[should_panic(expected = "BILLING_REGION")]
    fn a_region_other_than_virginia_stops_startup() {
        vars("ap-southeast-1", "12");
    }

    #[test]
    #[ignore = "billing: not implemented yet (todo!), see planning/billing.md"]
    #[should_panic(expected = "BILLING_TAX_PERCENT")]
    fn a_tax_that_is_not_a_number_stops_startup() {
        vars("us-east-1", "twelve");
    }

    #[test]
    #[ignore = "billing: not implemented yet (todo!), see planning/billing.md"]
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

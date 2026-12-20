use domain::{billing::CostSnapshot, errors::DomainError};

/// The kept answer of Cost Explorer: one file (`domain::billing::COST_FILE`) in the billing folder
/// (`BILLING_BUCKET` / `BILLING_ROOTDIR`). The account's, not a user's: no owner in the key.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait BillingCache {
    /// `None` when there is no file yet. A file that is there and can't be read (not JSON, from
    /// another shape) is an error and not `None`: it is not quietly paid for again.
    async fn read(&self) -> Result<Option<CostSnapshot>, DomainError>;

    /// Replaces the file. Last write wins: two refreshes at once are not prevented (a lambda has
    /// nothing to lock with), and what they write is the same.
    async fn write(&self, snapshot: &CostSnapshot) -> Result<(), DomainError>;
}

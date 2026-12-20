//! The month's AWS bill, for the owner's dashboard (`domain::billing`). No payload: the bill is
//! the account's, and nothing in a request changes what it is.

use domain::billing::Bill;
use serde::{Deserialize, Serialize};

use crate::response::DTO;

/// Answers `POST /hq/billing`. `NotAllowed` for anyone but the owner (`User::is_owner`): the page
/// takes that to mean "not for you" and shows nothing, not an error.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillResponse(pub Bill);
impl DTO for BillResponse {}

use crate::{auth::claims::WorkerId, types::time::Timestamp};

/// The text a creator's wallet signs to start a worker's machine (`./startup`), and the text the
/// api recovers the signer from (`StartupTicketVerifier`). One function, here, so the two can't
/// drift: the signer and the checker are different binaries.
///
/// Decided format (EIP-191 `personal_sign` of exactly this, `\n` between the lines):
///
/// ```text
/// plap-startup v1
/// <name>
/// <iat>
/// ```
///
/// `iat` is unix **seconds** (decimal). The first line separates this from every other thing the
/// same wallet signs (a login challenge, a plap-ec2 request): a signature made for one must not
/// pass for another. `name` is in it, so a ticket opens one slot only.
pub fn startup_message(_name: &WorkerId, _iat: Timestamp) -> String {
    todo!("startup: the three lines above, no trailing newline")
}

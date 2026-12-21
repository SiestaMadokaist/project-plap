use crate::{
    auth::claims::{WorkerId, WorkerInstanceId},
    types::time::Timestamp,
};

/// The text a creator's wallet signs to start a worker's machine (`./startup`), and the text the
/// api recovers the signer from (`StartupTicketVerifier`). One function, here, so the two can't
/// drift: the signer and the checker are different binaries.
///
/// Decided format (EIP-191 `personal_sign` of exactly this, `\n` between the lines):
///
/// ```text
/// plap-startup v3
/// <name>
/// <instance id>
/// <iat>
/// ```
///
/// `iat` is unix **seconds** (decimal). The first line separates this from every other thing the
/// same wallet signs (a login challenge, a plap-ec2 request): a signature made for one must not
/// pass for another. `name` (the slot) and the machine's instance id are both in it, so a ticket starts that one machine
/// in that one slot only.
pub fn startup_message(name: &WorkerId, instance: &WorkerInstanceId, iat: Timestamp) -> String {
    format!(
        "plap-startup v3
{}
{}
{}",
        name.0, instance.0, iat.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(name: &str, instance: &str, iat: i64) -> String {
        startup_message(
            &WorkerId(name.into()),
            &WorkerInstanceId(instance.into()),
            Timestamp(iat),
        )
    }

    #[test]
    fn it_is_four_lines_with_no_trailing_newline() {
        assert_eq!(
            msg("dash1", "i-abc", 1_700_000_000),
            "plap-startup v3\ndash1\ni-abc\n1700000000"
        );
    }

    #[test]
    fn a_different_slot_machine_or_time_is_a_different_message() {
        let a = msg("dash1", "i-abc", 1);
        assert_ne!(a, msg("dash2", "i-abc", 1));
        assert_ne!(a, msg("dash1", "i-def", 1));
        assert_ne!(a, msg("dash1", "i-abc", 2));
    }
}

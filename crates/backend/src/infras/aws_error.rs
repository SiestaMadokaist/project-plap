//! What an AWS failure says to whoever asked. AWS names the account, the role and the resource in
//! its errors, which is for whoever runs this, not for its users.
//!
//! The whole error is always logged, and `error!` also goes to Sentry. What is returned holds the
//! detail only outside Lambda; on Lambda it is no more than AWS's error code.

use aws_sdk_dynamodb::error::{DisplayErrorContext, ProvideErrorMetadata};

/// For a failed call of any AWS SDK: log it, and give the text to put in the `DomainError`.
pub fn aws_error<E: std::error::Error + ProvideErrorMetadata>(error: E) -> String {
    let code = error.code().map(str::to_string);
    report(DisplayErrorContext(&error).to_string(), code.as_deref())
}

/// The same for a failure that is only text, as the `aws` command line's.
pub fn aws_text_error(detail: String) -> String {
    report(detail, None)
}

fn report(detail: String, code: Option<&str>) -> String {
    let code = code.unwrap_or("no code");
    // the code is in the message, so Sentry groups by it; the rest differs on every request
    tracing::error!(%detail, "aws request failed: {code}");
    // set by Lambda itself, so a deployed api can't be taken for a local one
    let local = std::env::var_os("AWS_LAMBDA_RUNTIME_API").is_none();
    told(detail, code, local)
}

fn told(detail: String, code: &str, local: bool) -> String {
    if local {
        detail
    } else {
        format!("aws request failed: {code}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DETAIL: &str = "AccessDeniedException: arn:aws:sts::123456789012:assumed-role/x";

    #[test]
    fn on_lambda_only_the_code_is_told() {
        assert_eq!(
            told(DETAIL.into(), "AccessDeniedException", false),
            "aws request failed: AccessDeniedException"
        );
    }

    #[test]
    fn locally_the_whole_error_is_told() {
        assert_eq!(told(DETAIL.into(), "AccessDeniedException", true), DETAIL);
    }
}

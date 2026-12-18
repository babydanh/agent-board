//! Positional params of the four methods, as `server/src/rust/services.ts`
//! sends them: `limits [force]`, `history [days, force]`, `stats [range, force]`,
//! `claude [days, force]`. The windows are the ones the company dispatcher
//! accepts.

use pa_rpc::RpcError;
use serde_json::Value;

use super::stats::Range;

/// Days a history window may cover.
const HISTORY_DAYS: [u8; 3] = [1, 7, 30];
/// Days a Claude Code window may cover.
const CLAUDE_DAYS: [u8; 2] = [7, 30];

fn invalid(detail: &str) -> RpcError {
    RpcError::InvalidParams(detail.to_owned())
}

fn force_at(params: &Value, index: usize, method: &str) -> Result<bool, RpcError> {
    params
        .get(index)
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid(&format!("{method}: force must be a boolean")))
}

/// A whole number of days out of `allowed`.
fn days_at(params: &Value, allowed: &[u8], method: &str) -> Result<i64, RpcError> {
    let asked = params.get(0).and_then(Value::as_f64);
    allowed
        .iter()
        .find(|days| asked == Some(f64::from(**days)))
        .map(|days| i64::from(*days))
        .ok_or_else(|| invalid(&format!("{method}: days must be one of {allowed:?}")))
}

/// `[force]`.
///
/// # Errors
/// `InvalidParams`.
pub(crate) fn limits_params(params: &Value) -> Result<bool, RpcError> {
    force_at(params, 0, "limits")
}

/// `[days, force]`, days one of 1, 7, 30.
///
/// # Errors
/// `InvalidParams`.
pub(crate) fn history_params(params: &Value) -> Result<(i64, bool), RpcError> {
    Ok((
        days_at(params, &HISTORY_DAYS, "history")?,
        force_at(params, 1, "history")?,
    ))
}

/// `[range, force]`, range `7d`, `30d` or `all`.
///
/// # Errors
/// `InvalidParams`.
pub(crate) fn stats_params(params: &Value) -> Result<(Range, bool), RpcError> {
    let range = params
        .get(0)
        .and_then(Value::as_str)
        .and_then(Range::parse)
        .ok_or_else(|| invalid("stats: range must be 7d, 30d or all"))?;
    Ok((range, force_at(params, 1, "stats")?))
}

/// `[days, force]`, days 7 or 30.
///
/// # Errors
/// `InvalidParams`.
pub(crate) fn claude_params(params: &Value) -> Result<(i64, bool), RpcError> {
    Ok((
        days_at(params, &CLAUDE_DAYS, "claude")?,
        force_at(params, 1, "claude")?,
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn is_invalid<T>(result: &Result<T, RpcError>) -> bool {
        matches!(result, Err(RpcError::InvalidParams(_)))
    }

    #[test]
    fn limits_should_read_the_force_flag() {
        assert_eq!(limits_params(&json!([true])), Ok(true));
    }

    #[test]
    fn limits_should_refuse_a_non_boolean_force() {
        assert!(is_invalid(&limits_params(&json!(["yes"]))));
    }

    #[test]
    fn limits_should_refuse_missing_params() {
        assert!(is_invalid(&limits_params(&Value::Null)));
    }

    #[test]
    fn history_should_read_days_and_force() {
        assert_eq!(history_params(&json!([7, false])), Ok((7, false)));
    }

    #[test]
    fn history_should_accept_one_day() {
        assert_eq!(history_params(&json!([1, false])), Ok((1, false)));
    }

    #[test]
    fn history_should_accept_a_whole_number_written_with_a_fraction() {
        assert_eq!(history_params(&json!([30.0, true])), Ok((30, true)));
    }

    #[test]
    fn history_should_refuse_a_window_the_page_does_not_offer() {
        assert!(is_invalid(&history_params(&json!([14, false]))));
    }

    #[test]
    fn history_should_refuse_a_fractional_window() {
        assert!(is_invalid(&history_params(&json!([7.5, false]))));
    }

    #[test]
    fn history_should_refuse_a_missing_force() {
        assert!(is_invalid(&history_params(&json!([7]))));
    }

    #[test]
    fn stats_should_read_the_range() {
        assert_eq!(stats_params(&json!(["all", true])), Ok((Range::All, true)));
    }

    #[test]
    fn stats_should_refuse_an_unknown_range() {
        assert!(is_invalid(&stats_params(&json!(["1y", false]))));
    }

    #[test]
    fn claude_should_read_days() {
        assert_eq!(claude_params(&json!([30, false])), Ok((30, false)));
    }

    #[test]
    fn claude_should_refuse_one_day() {
        assert!(is_invalid(&claude_params(&json!([1, false]))));
    }
}

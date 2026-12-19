//! The spam rule (`spam.ts`): a session is spamming when some window holds at
//! least `callsPerWindow` calls, or the same intent label at least
//! `sameIntentPerWindow` times. Windows are half-open: two calls exactly one
//! window apart never share one.

use std::collections::HashMap;

use pa_protocol::messages::LedgerSpamRule;

/// One tool call: its time and intent label.
#[derive(Debug, Clone)]
pub(crate) struct SpamCall {
    pub(crate) t_ms: i64,
    pub(crate) intent: Option<String>,
}

/// Whether the calls break the rule, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpamVerdict {
    pub(crate) spamming: bool,
    pub(crate) reason: Option<String>,
}

const NOT_SPAMMING: SpamVerdict = SpamVerdict {
    spamming: false,
    reason: None,
};

fn label(call: &SpamCall) -> Option<&str> {
    call.intent.as_deref().filter(|label| !label.is_empty())
}

pub(crate) fn evaluate(calls: &[SpamCall], rule: &LedgerSpamRule) -> SpamVerdict {
    let window_ms = rule.window_minutes * 60_000;
    if window_ms <= 0 {
        return NOT_SPAMMING;
    }
    let mut ordered: Vec<&SpamCall> = calls.iter().collect();
    ordered.sort_by_key(|call| call.t_ms);
    let mut counts: HashMap<&str, i64> = HashMap::new();
    let mut peak_calls = 0;
    let mut peak_intent: Option<(&str, i64)> = None;
    let mut end = 0;
    for start in 0..ordered.len() {
        while end < ordered.len() && ordered[end].t_ms - ordered[start].t_ms < window_ms {
            if let Some(name) = label(ordered[end]) {
                let count = counts.get(name).copied().unwrap_or(0) + 1;
                counts.insert(name, count);
                if peak_intent.is_none_or(|(_, peak)| count > peak) {
                    peak_intent = Some((name, count));
                }
            }
            end += 1;
        }
        peak_calls = peak_calls.max(end - start);
        if let Some(name) = label(ordered[start]) {
            *counts.entry(name).or_insert(0) -= 1;
        }
    }
    if i64::try_from(peak_calls).unwrap_or(i64::MAX) >= rule.calls_per_window {
        return SpamVerdict {
            spamming: true,
            reason: Some(format!(
                "{peak_calls} lệnh trong {} phút",
                rule.window_minutes
            )),
        };
    }
    match peak_intent {
        Some((name, count)) if count >= rule.same_intent_per_window => SpamVerdict {
            spamming: true,
            reason: Some(format!(
                "lặp «{name}» {count} lần trong {} phút",
                rule.window_minutes
            )),
        },
        _ => NOT_SPAMMING,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> LedgerSpamRule {
        LedgerSpamRule {
            window_minutes: 5,
            calls_per_window: 3,
            same_intent_per_window: 2,
            lookback_minutes: 30,
        }
    }

    fn call(minute: i64, intent: Option<&str>) -> SpamCall {
        SpamCall {
            t_ms: minute * 60_000,
            intent: intent.map(str::to_owned),
        }
    }

    #[test]
    fn calls_in_one_window_should_be_spam() {
        let calls = [call(0, None), call(1, None), call(2, None)];
        assert_eq!(
            evaluate(&calls, &rule()).reason.as_deref(),
            Some("3 lệnh trong 5 phút")
        );
    }

    #[test]
    fn calls_one_window_apart_should_not_share_it() {
        let calls = [call(0, None), call(5, None), call(10, None)];
        assert!(!evaluate(&calls, &rule()).spamming);
    }

    #[test]
    fn a_repeated_intent_should_be_spam() {
        let calls = [call(0, Some("x")), call(1, Some("x"))];
        assert_eq!(
            evaluate(&calls, &rule()).reason.as_deref(),
            Some("lặp «x» 2 lần trong 5 phút")
        );
    }
}

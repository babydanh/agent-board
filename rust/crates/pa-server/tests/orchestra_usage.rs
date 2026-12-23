//! F2 over a real socket: what is left per account, read from a fake omp.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, next, until};

const RESETS: i64 = 1_797_957_200_000;
const FETCHED: i64 = 1_797_950_000_000;

/// What `omp usage --json --redact` prints.
fn payload() -> Value {
    json!({
        "generatedAt": FETCHED,
        "reports": [{
            "provider": "anthropic",
            "fetchedAt": FETCHED,
            "metadata": { "email": "fa*" },
            "limits": [
                { "id": "a", "label": "Claude 5 hour",
                  "window": { "label": "5h", "durationMs": 18_000_000, "resetsAt": RESETS },
                  "amount": { "usedFraction": 0.38 } },
                { "id": "b", "label": "Claude 7 day",
                  "window": { "label": "7d", "durationMs": 604_800_000 },
                  "scope": { "tier": "opus" },
                  "amount": {} }
            ]
        }],
        "disabledCredentials": [{ "provider": "google" }]
    })
}

async fn lab(output: &str) -> (Lab, Ws) {
    let lab = Lab::new().await;
    std::fs::write(lab.root.join("omp-usage.json"), output).unwrap();
    let mut ws = lab.connect().await;
    next(&mut ws).await;
    (lab, ws)
}

/// How often omp ran.
fn readings(lab: &Lab) -> usize {
    let log = std::fs::read_to_string(lab.root.join("omp-usage.json.log"));
    log.map_or(0, |log| log.lines().count())
}

async fn open(ws: &mut Ws) -> Value {
    let open = json!({ "type": "open", "topic": "usage", "params": {} });
    ask(ws, "u", &open).await;
    until(ws, |m| m["type"] == "push" && m["open"] == "u").await["data"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_is_read_only_once_it_is_shown_and_keeps_unknown_unknown() {
    let (lab, mut ws) = lab(&payload().to_string()).await;
    assert_eq!(readings(&lab), 0);
    assert_eq!(
        open(&mut ws).await,
        json!({
            "accounts": [
                { "provider": "anthropic", "name": "fa*", "state": "ok", "windows": [
                    { "label": "5 giờ", "leftPercent": 62, "resetsAt": RESETS },
                    { "label": "7 ngày · opus" }
                ] },
                { "provider": "google", "state": "signed_out", "windows": [] }
            ],
            "readAt": FETCHED
        })
    );
    assert_eq!(readings(&lab), 1);
    // Asking again within a minute reads nothing new.
    let refresh = json!({ "type": "usage.refresh", "params": {} });
    ask(&mut ws, "r", &refresh).await;
    let reply = until(&mut ws, |m| m["commandId"] == "r").await;
    assert_eq!(reply["type"], "reply");
    assert_eq!(reply["data"]["accounts"][0]["name"], "fa*");
    assert_eq!(readings(&lab), 1);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reading_that_fails_says_why_and_shows_no_number() {
    let (lab, mut ws) = lab("boom").await;
    assert_eq!(
        open(&mut ws).await,
        json!({ "accounts": [], "trouble": "Chưa đọc được hạn mức" })
    );
    lab.end().await;
}

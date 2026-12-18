//! Round-trip and limit tests for the types generated from `core/asyncapi.yaml`.
//!
//! The samples in `samples/mod.rs` are generated from the same schema by
//! `scripts/generate-rust-messages.ts`: one minimal valid message per variant, plus one
//! message per variant that sets every reachable nullable field to an explicit `null`.

#![expect(
    clippy::expect_used,
    reason = "test helpers panic with context when a generated sample is broken"
)]

mod samples;

use std::collections::BTreeSet;

use pa_protocol::{ClientMessage, LimitKind, ServerMessage};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

const UUID: &str = "00000000-0000-4000-8000-000000000000";

/// Decodes `json` as `T`, re-encodes it and returns both sides as JSON values.
fn round_trip<T: DeserializeOwned + Serialize>(json: &str) -> (Value, Value) {
    let expected: Value = serde_json::from_str(json).expect("sample is valid JSON");
    let decoded: T =
        serde_json::from_str(json).unwrap_or_else(|err| panic!("decode failed: {err}\n{json}"));
    let encoded = serde_json::to_value(&decoded).expect("encode succeeds");
    (expected, encoded)
}

fn assert_all_round_trip<T: DeserializeOwned + Serialize>(samples: &[&str]) {
    for sample in samples {
        let (expected, encoded) = round_trip::<T>(sample);
        assert_eq!(encoded, expected, "round trip changed the message");
    }
}

/// Every sample has its own `type`, so the samples cover distinct variants.
fn distinct_types(samples: &[&str]) -> usize {
    samples
        .iter()
        .map(|sample| {
            let value: Value = serde_json::from_str(sample).expect("sample is valid JSON");
            value["type"]
                .as_str()
                .expect("sample has a type")
                .to_owned()
        })
        .collect::<BTreeSet<_>>()
        .len()
}

#[test]
fn tc_rs_proto_01_every_server_message_variant_round_trips() {
    assert_eq!(
        distinct_types(samples::SERVER_MINIMAL),
        samples::SERVER_MINIMAL.len()
    );
    assert_all_round_trip::<ServerMessage>(samples::SERVER_MINIMAL);
}

#[test]
fn tc_rs_proto_01_every_client_message_variant_round_trips() {
    assert_eq!(
        distinct_types(samples::CLIENT_MINIMAL),
        samples::CLIENT_MINIMAL.len()
    );
    assert_all_round_trip::<ClientMessage>(samples::CLIENT_MINIMAL);
}

#[test]
fn tc_rs_proto_01_minimal_samples_pass_validate() {
    for sample in samples::SERVER_MINIMAL {
        let message: ServerMessage = serde_json::from_str(sample).expect("decodes");
        assert_eq!(message.validate(), Ok(()), "{sample}");
    }
    for sample in samples::CLIENT_MINIMAL {
        let message: ClientMessage = serde_json::from_str(sample).expect("decodes");
        assert_eq!(message.validate(), Ok(()), "{sample}");
    }
}

#[test]
fn tc_rs_proto_02_explicit_null_survives_in_server_messages() {
    assert_ne!(samples::SERVER_NULLS, [] as [&str; 0]);
    assert!(samples::SERVER_NULLS.iter().all(|s| s.contains("null")));
    assert_all_round_trip::<ServerMessage>(samples::SERVER_NULLS);
}

#[test]
fn tc_rs_proto_02_explicit_null_survives_in_client_messages() {
    assert_ne!(samples::CLIENT_NULLS, [] as [&str; 0]);
    assert!(samples::CLIENT_NULLS.iter().all(|s| s.contains("null")));
    assert_all_round_trip::<ClientMessage>(samples::CLIENT_NULLS);
}

fn project_settings_set(node_id: &str, value: &str) -> ClientMessage {
    let json = format!(
        r#"{{"type":"projectSettingsSet","requestId":"{UUID}","scope":"project","nodeId":"{node_id}","field":"maxParallel","value":{value}}}"#
    );
    serde_json::from_str(&json).expect("decodes")
}

#[test]
fn validate_rejects_string_over_max_length() {
    let err = project_settings_set(&"x".repeat(1025), "3")
        .validate()
        .unwrap_err();
    assert_eq!(err.path, "ProjectSettingsSetMessage.nodeId");
    assert_eq!(
        err.kind,
        LimitKind::MaxLength {
            max: 1024,
            actual: 1025
        }
    );
}

#[test]
fn validate_counts_max_length_in_characters_not_bytes() {
    let message = project_settings_set(&"\u{e9}".repeat(1024), "3");
    assert_eq!(message.validate(), Ok(()));
}

#[test]
fn validate_accepts_any_of_value_allowed_by_a_later_branch() {
    // 100 is above the first integer branch (max 24) but inside the number branch (max 500).
    assert_eq!(project_settings_set("n", "100").validate(), Ok(()));
}

#[test]
fn validate_rejects_any_of_value_above_every_branch() {
    assert!(project_settings_set("n", "600").validate().is_err());
}

#[test]
fn decode_rejects_unknown_field() {
    let json = r#"{"type":"webviewReady","unexpected":true}"#;
    assert!(serde_json::from_str::<ClientMessage>(json).is_err());
}

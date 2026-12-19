use rusqlite::Connection;
use serde_json::json;

use super::accounts::{
    is_valid_omp_provider, map_agy_models, map_claude_status, mask_email, omp_account,
};
use super::error::LibraryError;
use super::test_support::TempDir;

#[test]
fn mask_email_should_keep_two_characters_and_the_domain() {
    assert_eq!(
        mask_email("alice@example.com").as_deref(),
        Some("al***@example.com")
    );
    assert_eq!(
        mask_email("a@example.com").as_deref(),
        Some("a***@example.com")
    );
}

#[test]
fn mask_email_should_drop_an_address_without_a_local_part_or_domain() {
    assert_eq!(mask_email("@example.com"), None);
    assert_eq!(mask_email("alice@"), None);
    assert_eq!(mask_email("alice"), None);
}

#[test]
fn map_claude_status_should_keep_only_the_display_fields() {
    let status = map_claude_status(r#"{"loggedIn":true,"authMethod":"oauth","email":"alice@example.com","token":"x","orgName":7}"#)
        .expect("valid");
    assert_eq!(
        serde_json::Value::Object(status),
        json!({"loggedIn": true, "authMethod": "oauth", "email": "al***@example.com"})
    );
}

#[test]
fn map_claude_status_should_refuse_output_without_a_boolean_loggedin() {
    assert!(matches!(
        map_claude_status(r#"{"loggedIn":"yes"}"#),
        Err(LibraryError::Other(_))
    ));
    assert!(matches!(
        map_claude_status("not json"),
        Err(LibraryError::Other(_))
    ));
    assert!(matches!(
        map_claude_status("[]"),
        Err(LibraryError::Other(_))
    ));
}

#[test]
fn map_agy_models_should_skip_the_header_rules_and_blank_lines() {
    assert_eq!(
        map_agy_models("MODEL  ID\n-----\n| a |\n\n  b  \n+--+\n"),
        2
    );
    // "models" only starts with the word: it is a model row, not the header.
    assert_eq!(map_agy_models("model\nmodels\n"), 1);
    assert_eq!(map_agy_models(""), 0);
}

#[test]
fn is_valid_omp_provider_should_accept_lower_case_words_and_dashes_only() {
    assert!(is_valid_omp_provider("open-ai2"));
    assert!(!is_valid_omp_provider("OpenAI"));
    assert!(!is_valid_omp_provider(""));
    assert!(!is_valid_omp_provider("a b"));
}

fn seed(path: &str) {
    let db = Connection::open(path).expect("open");
    db.execute_batch(
        "CREATE TABLE auth_credentials (id INTEGER PRIMARY KEY, provider TEXT, credential_type TEXT, disabled_cause TEXT, updated_at TEXT, payload TEXT);
         CREATE TABLE auth_credential_blocks (credential_id INTEGER, blocked_until_ms INTEGER);
         INSERT INTO auth_credentials VALUES (1, 'anthropic', 'oauth', NULL, '2026-01-02T00:00:00Z', 'secret');
         INSERT INTO auth_credentials VALUES (2, 'openai', 'api_key', 'revoked', '2026-02-01T00:00:00Z', 'secret');
         INSERT INTO auth_credentials VALUES (3, 'anthropic', 'api_key', NULL, 1700000000, 'secret');
         INSERT INTO auth_credential_blocks VALUES (1, 1799999999999);",
    )
    .expect("seed");
}

#[test]
fn omp_account_should_list_providers_and_credentials_without_payloads() {
    let dir = TempDir::new("accounts");
    let path = dir.path().join("agent.db").to_string_lossy().into_owned();
    seed(&path);
    assert_eq!(
        omp_account(&path),
        json!({
            "tool": "omp",
            "loggedIn": true,
            "providers": ["anthropic", "openai"],
            "credentials": [
                {"provider": "anthropic", "credentialType": "oauth", "disabled": false, "updatedAt": "2026-01-02T00:00:00Z", "blockedUntilMs": 1_799_999_999_999_i64},
                {"provider": "openai", "credentialType": "api_key", "disabled": true, "disabledCause": "revoked", "updatedAt": "2026-02-01T00:00:00Z"},
                {"provider": "anthropic", "credentialType": "api_key", "disabled": false, "updatedAt": "1700000000"},
            ],
            "updatedAt": "2026-02-01T00:00:00Z",
        })
    );
}

#[test]
fn omp_account_should_report_a_missing_database() {
    let dir = TempDir::new("accounts");
    let path = dir.path().join("missing.db").to_string_lossy().into_owned();
    assert_eq!(
        omp_account(&path),
        json!({
            "tool": "omp",
            "loggedIn": false,
            "reason": "Không tìm thấy hoặc không thể đọc cơ sở dữ liệu xác thực omp.",
            "providers": [],
            "credentials": [],
        })
    );
}

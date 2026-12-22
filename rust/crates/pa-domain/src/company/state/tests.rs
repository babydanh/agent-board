use pa_protocol::messages::{
    CompanyRemoveChange, CompanyRemoveChangeEntity, CompanyRemoveChangeOp, CompanyRole,
};

use super::*;

fn counters_event(sequence: i64, base_revision: i64, session: i64) -> CompanyEvent {
    CompanyEvent {
        id: format!("event-{sequence}"),
        sequence,
        at: "2026-12-19T00:00:00.000Z".to_owned(),
        base_revision,
        changes: vec![
            serde_json::from_value(serde_json::json!({
                "entity": "counters", "op": "put", "id": "counters",
                "value": {"session": session, "task": 0, "contract": 0}
            }))
            .unwrap(),
        ],
    }
}

#[test]
fn initial_state_has_the_approved_bounds_and_zero_counters() {
    let state = create_initial_company_state("C:/workspace", None);
    assert_eq!(state.revision, 0);
    assert_eq!(
        state.counters,
        CompanyCounters {
            session: 0,
            task: 0,
            contract: 0
        }
    );
    let json = serde_json::to_value(&state.settings).unwrap();
    assert_eq!(json["maxRetainedSessions"], 10);
    assert_eq!(json["maxLiveRunners"], 4);
    assert_eq!(json["maxConcurrentModelCalls"], 4);
    assert_eq!(json["maxWorkers"], 4);
    assert_eq!(json["idleParkSeconds"], 120);
    assert_eq!(serde_json::to_value(&state).unwrap()["schemaVersion"], 1);
}

#[test]
fn initial_state_has_one_profile_per_role_on_the_fallback_models() {
    let state = create_initial_company_state("C:/workspace", None);
    let profiles = serde_json::to_value(&state.settings.role_profiles).unwrap();
    assert_eq!(
        profiles,
        serde_json::json!({
            "director": {"role": "director", "requestedModel": "openai-codex/gpt-6.1-sol", "thinking": "max", "workflowFingerprint": "", "toolsPolicy": "read-only"},
            "advisor": {"role": "advisor", "requestedModel": "openai-codex/gpt-6-luna", "thinking": "xhigh", "workflowFingerprint": "", "toolsPolicy": "read-only"},
            "worker": {"role": "worker", "requestedModel": "openai-codex/gpt-6-luna", "thinking": "xhigh", "workflowFingerprint": "", "toolsPolicy": "scoped-write"},
            "qa": {"role": "qa", "requestedModel": "openai-codex/gpt-6-luna", "thinking": "xhigh", "workflowFingerprint": "", "toolsPolicy": "verification-only"},
            "judge": {"role": "judge", "requestedModel": "openai-codex/gpt-6-luna", "thinking": "xhigh", "workflowFingerprint": "", "toolsPolicy": "read-only"},
            "chat": {"role": "chat", "requestedModel": "openai-codex/gpt-6-luna", "thinking": "xhigh", "workflowFingerprint": "", "toolsPolicy": "omp"},
        })
    );
    assert_eq!(state.settings.workspace_path, "C:/workspace");
    assert!(state.settings.verification_profiles.is_empty());
}

#[test]
fn apply_advances_the_revision_to_the_event_sequence() {
    let initial = create_initial_company_state("C:/workspace", None);
    let updated = apply_company_event(&initial, &counters_event(1, 0, 1)).unwrap();
    assert_eq!(updated.revision, 1);
    assert_eq!(updated.counters.session, 1);
    assert_eq!(initial.revision, 0, "the input state is never mutated");
}

#[test]
fn apply_refuses_a_stale_base_revision() {
    let initial = create_initial_company_state("C:/workspace", None);
    let updated = apply_company_event(&initial, &counters_event(1, 0, 1)).unwrap();
    let err = apply_company_event(&updated, &counters_event(2, 0, 2)).unwrap_err();
    assert_eq!(err.code, "company_revision_conflict");
}

#[test]
fn apply_refuses_a_sequence_that_does_not_follow() {
    let initial = create_initial_company_state("C:/workspace", None);
    let err = apply_company_event(&initial, &counters_event(3, 0, 1)).unwrap_err();
    assert_eq!(err.code, "company_sequence_conflict");
}

fn session_put(id: &str) -> CompanyChange {
    serde_json::from_value(serde_json::json!({
        "entity": "session", "op": "put", "id": id,
        "value": {
            "id": id, "code": "S-1", "name": "Worker 1", "role": "worker",
            "workstreamId": "w", "workspaceKey": "c:/w", "requestedModel": "m",
            "runEpoch": 0, "status": "parked", "lastUsedAt": "2026-12-19T00:00:00.000Z"
        }
    }))
    .unwrap()
}

#[test]
fn put_then_remove_session_round_trips() {
    let initial = create_initial_company_state("C:/w", None);
    let put = CompanyEvent {
        changes: vec![session_put("s1")],
        ..counters_event(1, 0, 0)
    };
    let with = apply_company_event(&initial, &put).unwrap();
    assert!(with.sessions.contains_key("s1"));
    let remove = CompanyEvent {
        changes: vec![CompanyChange::CompanyRemoveChange(CompanyRemoveChange {
            entity: CompanyRemoveChangeEntity::Session,
            op: CompanyRemoveChangeOp::Remove,
            id: "s1".to_owned(),
        })],
        ..counters_event(2, 1, 0)
    };
    let without = apply_company_event(&with, &remove).unwrap();
    assert!(!without.sessions.contains_key("s1"));
}

#[test]
fn usage_puts_append_to_the_session_bucket() {
    let usage = |n: i64| -> CompanyChange {
        serde_json::from_value(serde_json::json!({
            "entity": "usage", "op": "put", "id": "s1",
            "value": {
                "sessionId": "s1", "nativeSessionId": "n", "nativeEntryId": format!("e{n}"),
                "role": "worker", "model": "m", "provider": "p", "purpose": "turn",
                "input": n, "output": 0, "cacheRead": 0, "cacheWrite": 0,
                "timestamp": "2026-12-19T00:00:00.000Z", "source": "native_session",
                "availability": "available", "provenance": "own_turn", "runEpoch": 0
            }
        }))
        .unwrap()
    };
    let initial = create_initial_company_state("C:/w", None);
    let event = CompanyEvent {
        changes: vec![usage(1), usage(2)],
        ..counters_event(1, 0, 0)
    };
    let state = apply_company_event(&initial, &event).unwrap();
    assert_eq!(state.usage_index["s1"].len(), 2);
}

#[test]
fn missing_chat_profile_is_added_and_stored_profiles_stay() {
    let mut state = create_initial_company_state("C:/w", None);
    state.settings.role_profiles.remove("chat");
    state
        .settings
        .role_profiles
        .get_mut("director")
        .unwrap()
        .requested_model = "custom/x".to_owned();
    let repaired = with_missing_role_profiles(state, None);
    assert_eq!(
        repaired.settings.role_profiles["chat"].tools_policy,
        RoleProfileToolsPolicy::Omp
    );
    assert_eq!(
        repaired.settings.role_profiles["director"].requested_model,
        "custom/x"
    );
}

#[test]
fn host_roles_override_per_slot_and_report_mixed() {
    let roles = parse_host_model_roles_payload(
        r#"{"key":"modelRoles","type":"record","value":{"plan":"openai-codex/gpt-7:max","smol":"x/y"}}"#,
    );
    let resolution = resolve_company_model_roles(Some(&roles));
    let director = resolution.assignment(CompanyRole::Director).unwrap();
    assert_eq!(
        (director.model.as_str(), director.thinking.as_str()),
        ("openai-codex/gpt-7", "max")
    );
    assert_eq!(director.host_role, Some("plan"));
    let qa = resolution.assignment(CompanyRole::Qa).unwrap();
    assert_eq!(qa.host_role, None);
    assert_eq!(resolution.source, ModelSource::Mixed);
    assert_eq!(resolution.ignored_host_roles, vec!["smol".to_owned()]);
}

#[test]
fn default_host_role_fills_every_unset_role() {
    let roles = parse_host_model_roles_payload(r#"{"default":"p/m"}"#);
    let resolution = resolve_company_model_roles(Some(&roles));
    assert_eq!(resolution.source, ModelSource::Host);
    let worker = resolution.assignment(CompanyRole::Worker).unwrap();
    assert_eq!(
        (worker.model.as_str(), worker.thinking.as_str()),
        ("p/m", "xhigh")
    );
    assert!(!worker.thinking_from_host);
    assert_eq!(resolution.diagnostic, None);
}

#[test]
fn unreadable_payload_is_the_fallback() {
    let resolution = resolve_company_model_roles(Some(&parse_host_model_roles_payload("not json")));
    assert_eq!(resolution.source, ModelSource::Fallback);
    assert!(resolution.diagnostic.is_some());
}

#[test]
fn selector_split_follows_node_edge_cases() {
    let roles = parse_host_model_roles_payload(
        r#"{"plan":"gpt:max","task":"a/b:c/d","advisor":"  p/m  ","default":"has space"}"#,
    );
    // No slash at all still splits, as Node's indexOf('/') = -1 < colon.
    assert_eq!(
        roles["plan"],
        HostRoleSelector {
            model: "gpt".into(),
            thinking: Some("max".into())
        }
    );
    assert_eq!(
        roles["task"],
        HostRoleSelector {
            model: "a/b:c/d".into(),
            thinking: None
        }
    );
    assert_eq!(roles["advisor"].model, "p/m");
    assert!(!roles.contains_key("default"));
}

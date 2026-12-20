//! Parity with Node: every case in `parity.json` was run through the TypeScript functions
//! (`squadModel.ts`, `squadWiring.ts`, `core/src/squadCompleteness.ts`) and their answers recorded; each
//! test replays the inputs through the Rust port and compares with what Node answered.

use std::collections::{BTreeSet, HashMap};

use pa_protocol::messages::SquadRow;
use serde_json::{Value, json};

use super::completeness::warnings_of;
use super::leader::{parse_leader_reply, parse_squad_rows};
use super::members::{MemberSources, squad_members};
use super::model::{
    SquadCatalog, SquadMember, parse_squad_file, request_from_item, squad_file_text,
    squad_progress, to_wire_run,
};
use super::prompt::{LeaderPromptInput, build_leader_prompt};

const PARITY: &str = include_str!("parity.json");

fn parity() -> Value {
    serde_json::from_str(PARITY).expect("parity.json is JSON")
}

fn checked<T: serde::Serialize>(result: Result<T, String>) -> Value {
    match result {
        Ok(value) => json!({ "ok": true, "value": value }),
        Err(message) => json!({ "ok": false, "message": message }),
    }
}

fn from<T: serde::de::DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).expect("fixture shape")
}

#[test]
fn parse_leader_reply_should_answer_as_node() {
    let all = parity();
    let default_members: Vec<SquadMember> = from(&all["defaults"]["members"]);
    let default_catalog: SquadCatalog = from(&all["defaults"]["catalog"]);
    for (index, case) in all["replies"].as_array().unwrap().iter().enumerate() {
        let members: Vec<SquadMember> = case
            .get("members")
            .map_or_else(|| default_members.clone(), from);
        let catalog: SquadCatalog = case
            .get("catalog")
            .map_or_else(|| default_catalog.clone(), from);
        let open: BTreeSet<i64> = from(&case["open"]);
        let actual = checked(parse_leader_reply(
            case["output"].as_str().unwrap(),
            &members,
            &catalog,
            &open,
            case["compact"].as_bool().unwrap(),
        ));
        assert_eq!(
            actual, case["expected"],
            "reply case {index}: {}",
            case["output"]
        );
    }
}

#[test]
fn parse_squad_rows_should_answer_as_node() {
    let all = parity();
    let catalog: SquadCatalog = from(&all["defaults"]["catalog"]);
    let open: HashMap<String, String> = from(&all["defaults"]["open"]);
    let open_item = |sequence: i64| open.get(&sequence.to_string()).cloned();
    for (index, case) in all["rows"].as_array().unwrap().iter().enumerate() {
        let actual = checked(parse_squad_rows(&case["value"], &catalog, &open_item));
        assert_eq!(actual, case["expected"], "rows case {index}");
    }
}

#[test]
fn parse_squad_file_should_read_back_as_node() {
    for (index, case) in parity()["files"].as_array().unwrap().iter().enumerate() {
        let raw = &case["raw"];
        let parsed = parse_squad_file((!raw.is_null()).then_some(raw));
        let expected = &case["expected"];
        assert_eq!(
            parsed.corrupt,
            expected["corrupt"].as_bool().unwrap(),
            "file case {index}"
        );
        assert_eq!(
            json!(parsed.dropped),
            expected["dropped"],
            "file case {index}"
        );
        assert_eq!(
            serde_json::to_value(&parsed.file).unwrap(),
            expected["file"],
            "file case {index}"
        );
        assert_eq!(
            squad_file_text(&parsed.file),
            expected["text"].as_str().unwrap(),
            "file text {index}"
        );
    }
}

#[test]
fn warnings_of_should_answer_as_node() {
    let all = parity();
    let catalog: SquadCatalog = from(&all["defaults"]["catalog"]);
    for (index, case) in all["warnings"].as_array().unwrap().iter().enumerate() {
        let rows: Vec<SquadRow> = from(&case["rows"]);
        assert_eq!(
            json!(warnings_of(&rows, &catalog)),
            case["expected"],
            "warnings case {index}"
        );
    }
}

#[test]
fn build_leader_prompt_should_write_what_node_writes() {
    for (index, case) in parity()["prompts"].as_array().unwrap().iter().enumerate() {
        let input: LeaderPromptInput = from(&case["input"]);
        assert_eq!(
            build_leader_prompt(&input),
            case["expected"].as_str().unwrap(),
            "prompt case {index}"
        );
    }
}

#[test]
fn squad_members_should_list_the_team_as_node() {
    for (index, case) in parity()["members"].as_array().unwrap().iter().enumerate() {
        let sources: MemberSources = from(&case["sources"]);
        assert_eq!(
            json!(squad_members(&sources)),
            case["expected"],
            "members case {index}"
        );
    }
}

#[test]
fn request_from_item_should_join_as_node() {
    for case in parity()["requests"].as_array().unwrap() {
        let item = &case["item"];
        let text = request_from_item(
            item["text"].as_str().unwrap(),
            item["acceptance"].as_str(),
            item["result"].as_str(),
        );
        assert_eq!(text, case["expected"].as_str().unwrap());
    }
}

#[test]
fn to_wire_run_should_show_what_node_shows() {
    for (index, case) in parity()["wires"].as_array().unwrap().iter().enumerate() {
        let file = parse_squad_file(Some(
            &json!({ "version": 1, "revision": 0, "runs": [case["run"]] }),
        ));
        let run = &file.file.runs[0];
        let items: Vec<(Option<String>, String)> = case["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item["squadRunId"].as_str().map(str::to_owned),
                    item["status"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        let progress = squad_progress(
            run,
            items
                .iter()
                .map(|(id, status)| (id.as_deref(), status.as_str())),
        );
        assert_eq!(
            serde_json::to_value(to_wire_run(run, progress)).unwrap(),
            case["expected"],
            "wire case {index}"
        );
    }
}

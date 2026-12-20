//! Ports of `server/__tests__/stoppedSessions.test.ts` (`listStoppedSessions`).

use std::sync::Mutex;

use chrono::{Local, TimeZone};

use crate::ledger::db::SessionRow;
use crate::ledger::text::iso_time;

use super::progress::TranscriptFacts;
use super::stopped::{StoppedListRequest, StoppedPage, list_stopped_sessions};
use super::test_support::{FakeSource, session_row};
use super::tree::HerdrProjectSession;

/// Ledger wall-clock text for the n-th minute of a fixed day.
fn at(minute: u32, day: u32) -> String {
    format!("2026-10-{day:02} 10:{minute:02}:00")
}

fn row(id: &str, cwd: &str, ended: Option<String>) -> SessionRow {
    SessionRow {
        cwd: Some(cwd.to_owned()),
        ended_at: ended,
        ..session_row(id)
    }
}

fn ids(page: &StoppedPage) -> Vec<&str> {
    page.items
        .iter()
        .map(|item| item.text("sessionId").unwrap())
        .collect()
}

fn ask(limit: Option<f64>, cursor: Option<&String>) -> StoppedListRequest {
    StoppedListRequest {
        limit,
        cursor: cursor.cloned(),
        query: None,
    }
}

fn query(text: &str) -> StoppedListRequest {
    StoppedListRequest {
        query: Some(text.to_owned()),
        ..StoppedListRequest::default()
    }
}

#[tokio::test]
async fn keeps_every_ended_main_session_however_old_and_pages_them_newest_first() {
    let mut rows: Vec<SessionRow> = (0..25)
        .map(|minute| row(&format!("e{minute}"), "C:/w", Some(at(minute, 5))))
        .collect();
    rows.push(row("live", "C:/w", None));
    rows.push(SessionRow {
        agent_kind: Some("sub".to_owned()),
        ..row("sub", "C:/w", Some(at(30, 20)))
    });
    let source = FakeSource::with_sessions(rows);

    let first = list_stopped_sessions(&source, &[], &ask(Some(10.0), None))
        .await
        .unwrap();
    let expected: Vec<String> = (0..10).map(|index| format!("e{}", 24 - index)).collect();
    assert_eq!(ids(&first), expected);
    assert_eq!(first.total, 25);
    let second = list_stopped_sessions(&source, &[], &ask(Some(10.0), first.next_cursor.as_ref()))
        .await
        .unwrap();
    let expected: Vec<String> = (0..10).map(|index| format!("e{}", 14 - index)).collect();
    assert_eq!(ids(&second), expected);
    let third = list_stopped_sessions(&source, &[], &ask(Some(10.0), second.next_cursor.as_ref()))
        .await
        .unwrap();
    assert_eq!(ids(&third), vec!["e4", "e3", "e2", "e1", "e0"]);
    assert_eq!(third.next_cursor, None);
}

#[tokio::test]
async fn returns_session_nodes_in_the_ended_state_with_their_stop_time_and_folder() {
    let source = FakeSource::with_sessions(vec![row("one", "C:/w/app", Some(at(1, 20)))]);
    let page = list_stopped_sessions(&source, &[], &StoppedListRequest::default())
        .await
        .unwrap();
    let item = &page.items[0];
    assert_eq!(
        (
            item.text("kind"),
            item.text("sessionId"),
            item.text("state"),
            item.text("path"),
            item.text("parentId")
        ),
        (
            Some("session"),
            Some("one"),
            Some("ended"),
            Some("C:/w/app"),
            Some("C:/w/app")
        )
    );
    assert!(chrono::DateTime::parse_from_rfc3339(item.text("stoppedAt").unwrap()).is_ok());
}

#[tokio::test]
async fn does_not_repeat_or_skip_a_session_when_a_newer_one_ends_between_two_pages() {
    let rows = ["a", "b", "c", "d"]
        .iter()
        .zip(0..)
        .map(|(id, minute)| row(id, "C:/w", Some(at(minute, 20))))
        .collect();
    let source = FakeSource::with_sessions(rows);
    let first = list_stopped_sessions(&source, &[], &ask(Some(2.0), None))
        .await
        .unwrap();
    assert_eq!(ids(&first), vec!["d", "c"]);
    source
        .sessions
        .lock()
        .unwrap()
        .push(row("newer", "C:/w", Some(at(50, 20))));
    let second = list_stopped_sessions(&source, &[], &ask(Some(2.0), first.next_cursor.as_ref()))
        .await
        .unwrap();
    assert_eq!(ids(&second), vec!["b", "a"]);
}

#[tokio::test]
async fn breaks_a_tie_on_the_stop_time_by_id_so_a_page_boundary_never_loses_one() {
    let source = FakeSource::with_sessions(
        ["a", "b", "c"]
            .iter()
            .map(|id| row(id, "C:/w", Some(at(7, 20))))
            .collect(),
    );
    let first = list_stopped_sessions(&source, &[], &ask(Some(2.0), None))
        .await
        .unwrap();
    let second = list_stopped_sessions(&source, &[], &ask(Some(2.0), first.next_cursor.as_ref()))
        .await
        .unwrap();
    let mut all: Vec<&str> = ids(&first).into_iter().chain(ids(&second)).collect();
    all.sort_unstable();
    assert_eq!(all, vec!["a", "b", "c"]);
}

fn slept(minute: u32) -> String {
    iso_time(
        Local
            .with_ymd_and_hms(2026, 10, 20, 10, minute, 0)
            .earliest()
            .unwrap()
            .timestamp_millis(),
    )
}

#[tokio::test]
async fn merges_sleeping_herdr_panes_in_by_their_sleep_time_and_skips_a_row_a_pane_holds() {
    let source = FakeSource::with_sessions(vec![
        row("old", "C:/w", Some(at(1, 20))),
        row("claimed", "C:/w", Some(at(2, 20))),
    ]);
    let pane = |id: &str, status: &str, title: &str| HerdrProjectSession {
        id: id.to_owned(),
        cwd: "C:/w".to_owned(),
        status: status.to_owned(),
        title: title.to_owned(),
        ..HerdrProjectSession::default()
    };
    let panes = vec![
        HerdrProjectSession {
            slept_at: Some(slept(5)),
            ..pane("w1:p1", "sleeping", "Ngủ")
        },
        HerdrProjectSession {
            session_id: Some("claimed".to_owned()),
            slept_at: Some(slept(3)),
            ..pane("w1:p2", "sleeping", "Giữ phiên")
        },
        pane("w1:p3", "working", "Đang chạy"),
    ];
    let merged = list_stopped_sessions(&source, &panes, &StoppedListRequest::default())
        .await
        .unwrap();
    let ids: Vec<&str> = merged
        .items
        .iter()
        .map(|item| item.text("id").unwrap())
        .collect();
    assert_eq!(ids, vec!["herdr:w1:p1", "herdr:w1:p2", "omp:old"]);
}

#[tokio::test]
async fn reads_transcript_facts_only_for_the_page_it_returns() {
    let rows = (0..6)
        .map(|minute| SessionRow {
            session_file: Some(format!("C:/s/{minute}.jsonl")),
            ..row(&format!("s{minute}"), "C:/w", Some(at(minute, 20)))
        })
        .collect();
    let source = FakeSource {
        facts: Some(Box::new(|file| TranscriptFacts {
            request: Some(format!("from {file}")),
            ..TranscriptFacts::default()
        })),
        ..FakeSource::with_sessions(rows)
    };
    let page = list_stopped_sessions(&source, &[], &ask(Some(2.0), None))
        .await
        .unwrap();
    assert_eq!(source.facts_read.lock().unwrap().len(), 2);
    assert_eq!(page.items[0].text("request"), Some("from C:/s/5.jsonl"));
}

#[tokio::test]
async fn filters_by_folder_agent_name_or_id_and_counts_only_the_matches() {
    let source = FakeSource::with_sessions(vec![
        row("a1", "C:/w/web", Some(at(1, 20))),
        SessionRow {
            agent_name: Some("Thanh toán".to_owned()),
            ..row("a2", "C:/w/api", Some(at(2, 20)))
        },
        row("zz9", "C:/w/api", Some(at(3, 20))),
    ]);
    assert_eq!(
        ids(&list_stopped_sessions(&source, &[], &query("WEB"))
            .await
            .unwrap()),
        vec!["a1"]
    );
    let by_name = list_stopped_sessions(&source, &[], &query("thanh"))
        .await
        .unwrap();
    assert_eq!((ids(&by_name), by_name.total), (vec!["a2"], 1));
    assert_eq!(
        ids(&list_stopped_sessions(&source, &[], &query("zz9"))
            .await
            .unwrap()),
        vec!["zz9"]
    );
}

#[tokio::test]
async fn treats_a_dead_process_as_ended_when_it_was_last_seen() {
    let killed = SessionRow {
        pid: Some(4242),
        last_seen: Some(at(9, 20)),
        ..row("killed", "C:/w", None)
    };
    let source = FakeSource {
        alive: Some(|_| false),
        sessions: Mutex::new(vec![killed]),
        ..FakeSource::default()
    };
    let page = list_stopped_sessions(&source, &[], &StoppedListRequest::default())
        .await
        .unwrap();
    assert_eq!(ids(&page), vec!["killed"]);
}

#[tokio::test]
async fn answers_an_empty_list_with_no_cursor_and_refuses_a_cursor_it_cannot_read() {
    let source = FakeSource::default();
    let empty = list_stopped_sessions(&source, &[], &StoppedListRequest::default())
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_string(&empty).unwrap(),
        r#"{"items":[],"total":0}"#
    );
    let bad = StoppedListRequest {
        cursor: Some("rác".to_owned()),
        ..StoppedListRequest::default()
    };
    let refused = list_stopped_sessions(&source, &[], &bad).await.unwrap_err();
    assert_eq!(refused.user_message(), Some("Con trỏ trang không hợp lệ."));
}

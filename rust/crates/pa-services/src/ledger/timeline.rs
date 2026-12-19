//! Timeline (`timeline.ts`): pure bucketing of one window of ledger events into
//! swim lanes, sixty buckets per window, only non-empty buckets emitted.
//! `session` events are lifecycle noise and never count as calls.

use std::collections::{BTreeMap, HashMap};

use pa_protocol::messages::{
    LedgerSharedFile, LedgerSpamRule, LedgerTimeline, LedgerTimelineBucket, LedgerTimelineLane,
};

use super::constants::{
    DEFAULT_AGENT_KIND, TIMELINE_BUCKETS, TIMELINE_LIST_MAX, TIMELINE_MAX_LANES,
    TIMELINE_MAX_SHARED,
};
use super::db::{EventRow, SessionRow};
use super::spam::{SpamCall, evaluate};
use super::text::{format_time, locale_cmp, parse_time};

/// One event inside the window.
#[derive(Debug, Clone)]
pub(crate) struct TimelineEvent {
    pub(crate) t_ms: i64,
    pub(crate) session_id: String,
    pub(crate) kind: String,
    pub(crate) tool: Option<String>,
    pub(crate) path: Option<String>,
    pub(crate) path_key: Option<String>,
    pub(crate) repo: Option<String>,
    pub(crate) intent: Option<String>,
}

/// An event row as a timeline event; `None` when its time is unreadable.
pub(crate) fn event_of(row: &EventRow) -> Option<TimelineEvent> {
    Some(TimelineEvent {
        t_ms: parse_time(Some(&row.ts))?,
        session_id: row.session_id.clone(),
        kind: row.kind.clone(),
        tool: row.tool.clone(),
        path: row.path.clone(),
        path_key: row.path_key.clone(),
        repo: row.repo.clone(),
        intent: row.intent.clone(),
    })
}

#[derive(Clone, Copy)]
enum Category {
    Edit,
    Bash,
    Read,
    Other,
}

fn category_of(name: &str) -> Option<Category> {
    match name {
        "edit" | "write" => Some(Category::Edit),
        "bash" | "git" => Some(Category::Bash),
        "read" | "grep" | "search" | "glob" | "find" | "ls" => Some(Category::Read),
        _ => None,
    }
}

/// `kind` decides when it names a category, else `tool`.
fn tool_category(kind: &str, tool: Option<&str>) -> Category {
    category_of(kind)
        .or_else(|| tool.and_then(category_of))
        .unwrap_or(Category::Other)
}

#[derive(Default)]
struct Tally {
    counts: [i64; 4],
    intents: Vec<String>,
    files: Vec<String>,
}

fn add_unique(list: &mut Vec<String>, value: &str) {
    if !list.iter().any(|item| item == value) {
        list.push(value.to_owned());
    }
}

struct Lane {
    session_id: String,
    repo: Option<String>,
    latest_ms: i64,
    total: i64,
    calls: Vec<SpamCall>,
    buckets: BTreeMap<i64, Tally>,
}

fn filled(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|text| !text.is_empty())
}

pub(crate) fn build(
    window_minutes: i64,
    now_ms: i64,
    mut events: Vec<TimelineEvent>,
    sessions: &[SessionRow],
    rule: &LedgerSpamRule,
) -> LedgerTimeline {
    let window_ms = window_minutes * 60_000;
    let start_ms = now_ms - window_ms;
    let bucket_ms = (window_ms / TIMELINE_BUCKETS).max(1);
    let meta: HashMap<&str, &SessionRow> = sessions
        .iter()
        .map(|row| (row.session_id.as_str(), row))
        .collect();
    let mut lanes: Vec<Lane> = Vec::new();
    // (bucket, path key) -> (path, sessions)
    let mut cells: HashMap<(i64, String), (String, Vec<String>)> = HashMap::new();
    events
        .retain(|event| event.kind != "session" && event.t_ms >= start_ms && event.t_ms <= now_ms);
    events.sort_by_key(|event| event.t_ms);
    for event in &events {
        let index = ((event.t_ms - start_ms) / bucket_ms).min(TIMELINE_BUCKETS - 1);
        let category = tool_category(&event.kind, event.tool.as_deref());
        let lane = if let Some(found) = lanes
            .iter()
            .position(|lane| lane.session_id == event.session_id)
        {
            &mut lanes[found]
        } else {
            lanes.push(Lane {
                session_id: event.session_id.clone(),
                repo: None,
                latest_ms: event.t_ms,
                total: 0,
                calls: Vec::new(),
                buckets: BTreeMap::new(),
            });
            let last = lanes.len() - 1;
            &mut lanes[last]
        };
        lane.total += 1;
        lane.latest_ms = event.t_ms;
        if let Some(repo) = filled(event.repo.as_ref()) {
            lane.repo = Some(repo.to_owned());
        }
        lane.calls.push(SpamCall {
            t_ms: event.t_ms,
            intent: event.intent.clone(),
        });
        let bucket = lane.buckets.entry(index).or_default();
        bucket.counts[category as usize] += 1;
        if let Some(intent) = filled(event.intent.as_ref()) {
            add_unique(&mut bucket.intents, intent);
        }
        // `path ?? pathKey` and `pathKey ?? path`: null falls through, an empty string does not.
        if let Some(file) = event
            .path
            .as_ref()
            .or(event.path_key.as_ref())
            .filter(|file| !file.is_empty())
        {
            add_unique(&mut bucket.files, file);
        }
        let shared_key = event
            .path_key
            .as_ref()
            .or(event.path.as_ref())
            .filter(|key| !key.is_empty());
        if let (Category::Edit, Some(key)) = (category, shared_key) {
            let cell = cells.entry((index, key.clone())).or_insert_with(|| {
                (
                    event.path.clone().unwrap_or_else(|| key.clone()),
                    Vec::new(),
                )
            });
            add_unique(&mut cell.1, &event.session_id);
        }
    }
    let (shared, shared_truncated) = shared_files(cells);
    lanes.sort_by(|a, b| {
        b.latest_ms
            .cmp(&a.latest_ms)
            .then_with(|| locale_cmp(&a.session_id, &b.session_id))
    });
    let truncated = lanes.len() > TIMELINE_MAX_LANES || shared_truncated;
    let out_lanes = lanes
        .into_iter()
        .take(TIMELINE_MAX_LANES)
        .map(|lane| {
            let row = meta.get(lane.session_id.as_str());
            lane_view(lane, row, rule)
        })
        .collect();
    LedgerTimeline {
        window_minutes,
        bucket_seconds: window_minutes * 60 / TIMELINE_BUCKETS,
        started_at: format_time(start_ms),
        ended_at: format_time(now_ms),
        lanes: out_lanes,
        shared,
        truncated,
    }
}

fn shared_files(
    cells: HashMap<(i64, String), (String, Vec<String>)>,
) -> (Vec<LedgerSharedFile>, bool) {
    let mut ordered: Vec<_> = cells.into_iter().collect();
    ordered.sort_by(|((a_index, a_key), _), ((b_index, b_key), _)| {
        a_index.cmp(b_index).then_with(|| locale_cmp(a_key, b_key))
    });
    let mut shared = Vec::new();
    for ((index, _), (path, mut members)) in ordered {
        members.sort_by(|a, b| locale_cmp(a, b));
        for i in 0..members.len() {
            for j in i + 1..members.len() {
                if shared.len() >= TIMELINE_MAX_SHARED {
                    return (shared, true);
                }
                shared.push(LedgerSharedFile {
                    a: members[i].clone(),
                    b: members[j].clone(),
                    path: path.clone(),
                    bucket: index,
                });
            }
        }
    }
    (shared, false)
}

fn lane_view(lane: Lane, meta: Option<&&SessionRow>, rule: &LedgerSpamRule) -> LedgerTimelineLane {
    let verdict = evaluate(&lane.calls, rule);
    LedgerTimelineLane {
        agent_kind: meta
            .and_then(|row| row.agent_kind.clone())
            .unwrap_or_else(|| DEFAULT_AGENT_KIND.to_owned()),
        agent_name: meta
            .and_then(|row| row.agent_name.clone())
            .unwrap_or_default(),
        session_id: lane.session_id,
        repo: lane.repo,
        spamming: verdict.spamming,
        spam_reason: verdict.reason,
        total: lane.total,
        buckets: lane
            .buckets
            .into_iter()
            .map(|(index, tally)| LedgerTimelineBucket {
                index,
                edit: tally.counts[Category::Edit as usize],
                bash: tally.counts[Category::Bash as usize],
                read: tally.counts[Category::Read as usize],
                other: tally.counts[Category::Other as usize],
                intents: tally.intents.into_iter().take(TIMELINE_LIST_MAX).collect(),
                files: tally.files.into_iter().take(TIMELINE_LIST_MAX).collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::view::spam_rule;

    fn event(
        session: &str,
        minutes_ago: i64,
        kind: &str,
        path_key: Option<&str>,
        now: i64,
    ) -> TimelineEvent {
        TimelineEvent {
            t_ms: now - minutes_ago * 60_000,
            session_id: session.to_owned(),
            kind: kind.to_owned(),
            tool: None,
            path: None,
            path_key: path_key.map(str::to_owned),
            repo: None,
            intent: None,
        }
    }

    #[test]
    fn session_events_should_never_count() {
        let now = 1_765_000_000_000;
        let built = build(
            60,
            now,
            vec![event("s", 1, "session", None, now)],
            &[],
            &spam_rule(),
        );
        assert_eq!(built.lanes, Vec::new());
    }

    #[test]
    fn two_sessions_editing_one_file_in_a_bucket_should_share_it() {
        let now = 1_765_000_000_000;
        let events = vec![
            event("b", 3, "edit", Some("f"), now),
            event("a", 3, "edit", Some("f"), now),
        ];
        let built = build(60, now, events, &[], &spam_rule());
        assert_eq!(
            built
                .shared
                .iter()
                .map(|s| (s.a.as_str(), s.b.as_str()))
                .collect::<Vec<_>>(),
            vec![("a", "b")]
        );
    }

    #[test]
    fn categories_should_follow_kind_then_tool() {
        let now = 1_765_000_000_000;
        let mut grep = event("s", 1, "tool", None, now);
        grep.tool = Some("grep".to_owned());
        let built = build(60, now, vec![grep], &[], &spam_rule());
        assert_eq!(built.lanes[0].buckets[0].read, 1);
    }
}

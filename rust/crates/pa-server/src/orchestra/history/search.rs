//! Where F7 looks: the conductors' conversations and jobs, and the activity ledger.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use pa_domain::company::pool::parse_iso_millis;
use pa_orchestra::contract::history::{Hit, HitKind};
use pa_orchestra::wire::{ChatBody, Orchestra};
use pa_protocol::messages::{LedgerTimeline, LedgerTimelineLane};
use pa_rpc::Service as _;
use pa_services::ledger::{Ledger, LedgerSettings};
use serde_json::json;

use crate::orchestra::shared::redact::redact;

/// Characters shown before and after what was found.
const AROUND: usize = 60;
/// The ledger is asked twice: a day in fine steps, then a week in coarse ones.
const WINDOW_MINUTES: [i64; 2] = [24 * 60, 7 * 24 * 60];
const LEDGER_TIMEOUT: Duration = Duration::from_secs(10);

fn low(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Lower case, one character for each, so that positions stay.
pub(super) fn fold(text: &str) -> String {
    text.chars().map(low).collect()
}

/// The words around the first place `needle` (folded) is found in what may be shown of `text`.
pub(super) fn snippet(text: &str, needle: &str) -> Option<String> {
    let shown = redact(text);
    let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    let folded = fold(&shown);
    let start = folded[..folded.find(needle)?].chars().count();
    let total = folded.chars().count();
    let from = start.saturating_sub(AROUND);
    let to = (start + needle.chars().count() + AROUND).min(total);
    let part: String = shown.chars().skip(from).take(to - from).collect();
    let cut = |is_cut| if is_cut { "…" } else { "" };
    Some(format!("{}{part}{}", cut(from > 0), cut(to < total)))
}

/// Chat lines and jobs of every conductor.
pub(super) fn conductors(orchestras: &[Orchestra], needle: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    for orchestra in orchestras {
        chat(orchestra, needle, &mut hits);
        jobs(orchestra, needle, &mut hits);
    }
    hits
}

fn chat(orchestra: &Orchestra, needle: &str, hits: &mut Vec<Hit>) {
    for item in &orchestra.chat {
        let text = match &item.body {
            ChatBody::User { text } | ChatBody::Text { text } | ChatBody::Error { text } => text,
            ChatBody::Job { .. } => continue,
        };
        let Some(snippet) = snippet(text, needle) else {
            continue;
        };
        hits.push(Hit {
            hit_id: Some(format!("c:{}", orchestra.id)),
            kind: HitKind::Chat,
            title: orchestra.name.clone(),
            snippet,
            at: Some(item.at),
            id: Some(orchestra.id.clone()),
            job_id: None,
        });
    }
}

fn jobs(orchestra: &Orchestra, needle: &str, hits: &mut Vec<Hit>) {
    for job in &orchestra.jobs {
        let text = std::iter::once(&job.title).chain(&job.tail);
        let Some(snippet) = text.into_iter().find_map(|text| snippet(text, needle)) else {
            continue;
        };
        hits.push(Hit {
            hit_id: None,
            kind: HitKind::Job,
            title: redact(&job.title),
            snippet,
            at: job.ended_at.or(job.started_at),
            id: Some(orchestra.id.clone()),
            job_id: Some(job.id.clone()),
        });
    }
}

/// Intents and files of the activity ledger of `home`; nothing when there is none. The ledger is
/// opened for this one search and only read.
pub(super) async fn activity(home: PathBuf, needle: &str) -> Vec<Hit> {
    let settings = LedgerSettings {
        home: Some(home),
        ..LedgerSettings::default()
    };
    let ledger = Ledger::new(pa_rpc::Registry::new().hub(), &settings);
    let mut hits = Vec::new();
    let mut seen = HashSet::new();
    for window in WINDOW_MINUTES {
        let call = ledger.call("timeline", json!([window]));
        let Ok(Ok(reply)) = tokio::time::timeout(LEDGER_TIMEOUT, call).await else {
            continue;
        };
        let Ok(timeline) = serde_json::from_value::<LedgerTimeline>(reply) else {
            continue;
        };
        let start = parse_iso_millis(&timeline.started_at).unwrap_or(0);
        let step = timeline.bucket_seconds.saturating_mul(1000);
        for lane in &timeline.lanes {
            lane_hits(lane, (start, step), needle, &mut seen, &mut hits);
        }
    }
    hits
}

fn lane_hits(
    lane: &LedgerTimelineLane,
    (start, step): (i64, i64),
    needle: &str,
    seen: &mut HashSet<(String, String)>,
    hits: &mut Vec<Hit>,
) {
    // Newest bucket first, so the one kept of two equal lines is the newest.
    for bucket in lane.buckets.iter().rev() {
        for text in bucket.intents.iter().chain(&bucket.files) {
            let Some(snippet) = snippet(text, needle) else {
                continue;
            };
            if !seen.insert((lane.session_id.clone(), snippet.clone())) {
                continue;
            }
            hits.push(Hit {
                hit_id: None,
                kind: HitKind::Activity,
                title: redact(&lane.agent_name),
                snippet,
                at: Some(start.saturating_add(bucket.index.saturating_mul(step))),
                id: None,
                job_id: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_snippet_keeps_the_original_letters_and_marks_cuts() {
        let text = format!("{} Đội Hình {}", "a".repeat(100), "b".repeat(100));
        let shown = snippet(&text, &fold("ĐỘI hình")).unwrap();
        assert!(shown.starts_with('…') && shown.ends_with('…'), "{shown}");
        assert!(shown.contains("Đội Hình"));
        assert_eq!(snippet("short", "long"), None);
    }
}

//! Claude Code token usage per account, read from the transcripts Claude Code
//! writes under `~/.claude/projects` (`claudeUsage.ts`).
//!
//! Only the usage fields of assistant records are read. Claude Code writes one
//! assistant message on several lines and can copy history into a resumed
//! transcript, so every message counts once, keyed by message id and request
//! id. Reading is incremental: each file keeps a byte offset and the
//! unterminated tail, a pass reads at most a byte budget (newest files first),
//! and counts are kept per session and local day so a later account map or
//! window needs no re-read. A session maps to an account only through
//! `~/.claude-session-acc.json`; credentials are never opened: account numbers
//! come from the account file NAMES alone.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::clock::{local_day_key, parse_timestamp_ms};
use super::fields::{field, num, number_field, string_field};

const TRANSCRIPT_EXTENSION: &str = ".jsonl";
const ACCOUNT_FILE_PREFIX: &str = ".claude-acc";
const ACCOUNT_FILE_SUFFIX: &str = ".xml";

/// `UsageClaudeTokens`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Tokens {
    pub(crate) input: f64,
    pub(crate) output: f64,
    pub(crate) cache_read: f64,
    pub(crate) cache_write: f64,
}

impl Tokens {
    fn add(&mut self, other: Self) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }

    fn to_value(self) -> Value {
        json!({
            "input": num(self.input),
            "output": num(self.output),
            "cacheRead": num(self.cache_read),
            "cacheWrite": num(self.cache_write),
        })
    }
}

/// `ClaudeUsageEntry`: one assistant message.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UsageEntry {
    /// `message.id:requestId`: the same message written twice has the same key.
    pub(crate) key: String,
    pub(crate) session_id: String,
    pub(crate) timestamp_ms: i64,
    pub(crate) tokens: Tokens,
}

/// `ClaudeDayBucket`: one session's usage on one local day.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct DayBucket {
    pub(crate) requests: u64,
    pub(crate) tokens: Tokens,
}

/// Session id, then local day (`YYYY-MM-DD`), then usage.
pub(crate) type Buckets = HashMap<String, BTreeMap<String, DayBucket>>;

/// `ClaudeScanOptions`.
#[derive(Debug, Clone)]
pub(crate) struct ScanOptions {
    pub(crate) projects_dir: PathBuf,
    /// Files last written before this are never opened.
    pub(crate) min_mtime_ms: f64,
    /// Files written since this make up the requested window; `complete` speaks for them.
    pub(crate) window_min_mtime_ms: f64,
    pub(crate) budget_bytes: u64,
    pub(crate) chunk_bytes: u64,
}

/// `ClaudeScanProgress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Progress {
    /// True when every window file has been read to its current end.
    pub(crate) complete: bool,
    pub(crate) scanned_bytes: u64,
    pub(crate) total_bytes: u64,
}

fn count(source: &Value, key: &str) -> f64 {
    number_field(source, key).unwrap_or(0.0)
}

/// `parseClaudeUsageLine`: one transcript line as a usage entry, or `None` for anything else.
pub(crate) fn parse_claude_usage_line(line: &str) -> Option<UsageEntry> {
    // Most lines are not assistant records, and the big ones are tool output: skip them before
    // paying for the parse. Claude Code writes compact JSON, so the type appears exactly so.
    if !line.contains("\"type\":\"assistant\"") || !line.contains("\"usage\"") {
        return None;
    }
    let record: Value = serde_json::from_str(line).ok()?;
    if field(&record, "type").as_str() != Some("assistant") {
        return None;
    }
    let message = field(&record, "message");
    let usage = field(message, "usage");
    let id = string_field(message, "id");
    let session_id = string_field(&record, "sessionId");
    let timestamp_ms = parse_timestamp_ms(string_field(&record, "timestamp"))?;
    if id.is_empty() || session_id.is_empty() {
        return None;
    }
    let tokens = Tokens {
        input: count(usage, "input_tokens"),
        output: count(usage, "output_tokens"),
        cache_read: count(usage, "cache_read_input_tokens"),
        cache_write: count(usage, "cache_creation_input_tokens"),
    };
    if tokens.input + tokens.output + tokens.cache_read + tokens.cache_write == 0.0 {
        return None;
    }
    Some(UsageEntry {
        key: format!("{id}:{}", string_field(&record, "requestId")),
        session_id: session_id.to_owned(),
        timestamp_ms,
        tokens,
    })
}

/// An account number as text: digits only, no leading zeros (`String(Number(text))`).
fn account_number(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok().map(|number| number.to_string())
}

/// The account a session-map value names: `{acc, pid}`, or the bare account of older entries.
fn account_of(value: &Value) -> Option<String> {
    let raw = if value.is_object() {
        field(value, "acc")
    } else {
        value
    };
    match raw {
        Value::String(text) => account_number(text),
        Value::Number(number) => number.as_u64().map(|whole| whole.to_string()).or_else(|| {
            number
                .as_f64()
                .filter(|f| f.fract() == 0.0 && *f >= 0.0)
                .and_then(|f| account_number(&format!("{f:.0}")))
        }),
        _ => None,
    }
}

/// `parseSessionAccounts`: `~/.claude-session-acc.json` as session id to account number.
pub(crate) fn parse_session_accounts(text: &str) -> HashMap<String, String> {
    let Ok(Value::Object(entries)) = serde_json::from_str::<Value>(text) else {
        return HashMap::new();
    };
    entries
        .iter()
        .filter_map(|(session, value)| Some((session.clone(), account_of(value)?)))
        .collect()
}

/// `accountsFromHomeNames`: account numbers from `.claude-acc<N>.xml` names, numerically.
pub(crate) fn accounts_from_home_names(names: &[String]) -> Vec<String> {
    let mut numbers: Vec<u64> = names
        .iter()
        .filter_map(|name| {
            let digits = name
                .strip_prefix(ACCOUNT_FILE_PREFIX)?
                .strip_suffix(ACCOUNT_FILE_SUFFIX)?;
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.parse().ok()
        })
        .collect();
    numbers.sort_unstable();
    numbers.iter().map(u64::to_string).collect()
}

/// One account's totals over the window.
#[derive(Default)]
struct AccountTotals {
    sessions: u64,
    requests: u64,
    tokens: Tokens,
    daily: BTreeMap<String, DayBucket>,
}

impl AccountTotals {
    fn add_session(&mut self, days: &BTreeMap<String, DayBucket>, since_day: &str) {
        let mut used = false;
        for (day, bucket) in days.iter().filter(|(day, _)| day.as_str() >= since_day) {
            used = true;
            self.requests += bucket.requests;
            self.tokens.add(bucket.tokens);
            let daily = self.daily.entry(day.clone()).or_default();
            daily.requests += bucket.requests;
            daily.tokens.add(bucket.tokens);
        }
        if used {
            self.sessions += 1;
        }
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "request counts are far below 2^53"
    )]
    fn to_value(&self, account: Option<&str>) -> Value {
        let daily: Vec<Value> = self
            .daily
            .iter()
            .map(|(day, bucket)| {
                json!({"day": day, "requests": num(bucket.requests as f64), "tokens": bucket.tokens.to_value()})
            })
            .collect();
        let mut row = json!({
            "sessions": num(self.sessions as f64),
            "requests": num(self.requests as f64),
            "tokens": self.tokens.to_value(),
            "daily": daily,
        });
        if let (Some(account), Some(map)) = (account, row.as_object_mut()) {
            map.insert("account".to_owned(), account.into());
        }
        row
    }
}

/// `buildClaudeAccounts`: usage per account from `since_day` on. Every known account appears,
/// idle ones at zero, in number order; sessions the map does not name make one unmapped row at
/// the end, only when they used tokens.
pub(crate) fn build_claude_accounts(
    buckets: &Buckets,
    session_accounts: &HashMap<String, String>,
    configured: &[String],
    since_day: &str,
) -> Vec<Value> {
    let mut known: BTreeMap<u64, (String, AccountTotals)> = BTreeMap::new();
    for account in configured.iter().chain(session_accounts.values()) {
        if let Ok(number) = account.parse::<u64>() {
            known
                .entry(number)
                .or_insert_with(|| (account.clone(), AccountTotals::default()));
        }
    }
    let mut unmapped = AccountTotals::default();
    for (session, days) in buckets {
        let into = match session_accounts.get(session) {
            None => Some(&mut unmapped),
            Some(account) => account
                .parse::<u64>()
                .ok()
                .and_then(|number| known.get_mut(&number))
                .map(|(_, totals)| totals),
        };
        if let Some(into) = into {
            into.add_session(days, since_day);
        }
    }
    let mut rows: Vec<Value> = known
        .values()
        .map(|(account, totals)| totals.to_value(Some(account)))
        .collect();
    if unmapped.requests > 0 {
        rows.push(unmapped.to_value(None));
    }
    rows
}

/// A transcript found under the projects folder.
struct Transcript {
    file: PathBuf,
    size: u64,
    mtime_ms: f64,
}

/// Transcript paths under `dir`, `depth` folder levels deep. A folder that cannot be read is skipped.
async fn list_transcripts(dir: &Path, depth: u32) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![(dir.to_path_buf(), depth)];
    while let Some((folder, left)) = pending.pop() {
        let Ok(mut entries) = tokio::fs::read_dir(&folder).await else {
            continue;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let Ok(kind) = entry.file_type().await else {
                continue;
            };
            if kind.is_dir() && left > 0 {
                pending.push((entry.path(), left - 1));
            } else if kind.is_file()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(TRANSCRIPT_EXTENSION)
            {
                found.push(entry.path());
            }
        }
    }
    found
}

/// The transcripts written since `min_mtime_ms`, newest first.
async fn stat_transcripts(files: Vec<PathBuf>, min_mtime_ms: f64) -> Vec<Transcript> {
    let mut found = Vec::new();
    for file in files {
        let Ok(meta) = tokio::fs::metadata(&file).await else {
            continue;
        };
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0);
        if mtime_ms >= min_mtime_ms {
            found.push(Transcript {
                file,
                size: meta.len(),
                mtime_ms,
            });
        }
    }
    found.sort_by(|left, right| right.mtime_ms.total_cmp(&left.mtime_ms));
    found
}

/// `ClaudeUsageScanner`: incremental reads of the transcripts, kept between passes.
#[derive(Debug, Default)]
pub(crate) struct Scanner {
    files: HashMap<PathBuf, FileState>,
    seen: HashSet<String>,
    buckets: Buckets,
    last_ms: i64,
}

/// How far one file has been read, and its unterminated tail.
#[derive(Debug, Default)]
struct FileState {
    offset: u64,
    carry: Vec<u8>,
}

impl Scanner {
    /// The counts so far.
    pub(crate) fn buckets(&self) -> &Buckets {
        &self.buckets
    }

    /// Newest request read so far, or `None` before any.
    pub(crate) fn last_activity_ms(&self) -> Option<i64> {
        (self.last_ms > 0).then_some(self.last_ms)
    }

    /// Reads new transcript bytes, newest files first, until the budget runs out.
    pub(crate) async fn scan(&mut self, options: &ScanOptions, max_depth: u32) -> Progress {
        let names = list_transcripts(&options.projects_dir, max_depth).await;
        let files = stat_transcripts(names, options.min_mtime_ms).await;
        let mut budget = options.budget_bytes;
        for entry in &files {
            if budget == 0 {
                break;
            }
            budget =
                budget.saturating_sub(self.read_file(entry, budget, options.chunk_bytes).await);
        }
        let in_window = files
            .iter()
            .filter(|entry| entry.mtime_ms >= options.window_min_mtime_ms);
        let (mut total_bytes, mut scanned_bytes) = (0, 0);
        for entry in in_window {
            total_bytes += entry.size;
            scanned_bytes += entry
                .size
                .min(self.files.get(&entry.file).map_or(0, |state| state.offset));
        }
        Progress {
            complete: scanned_bytes >= total_bytes,
            scanned_bytes,
            total_bytes,
        }
    }

    /// Reads up to `budget` new bytes of one file; returns how many it read.
    async fn read_file(&mut self, entry: &Transcript, budget: u64, chunk_bytes: u64) -> u64 {
        let mut state = self.files.remove(&entry.file).unwrap_or_default();
        // A file that shrank was rewritten: read it again; the seen keys keep old messages from counting twice.
        if entry.size < state.offset {
            state = FileState::default();
        }
        let want = (entry.size - state.offset).min(budget);
        let read = if want == 0 {
            0
        } else {
            self.read_chunks(entry, &mut state, want, chunk_bytes).await
        };
        self.files.insert(entry.file.clone(), state);
        read
    }

    async fn read_chunks(
        &mut self,
        entry: &Transcript,
        state: &mut FileState,
        want: u64,
        chunk_bytes: u64,
    ) -> u64 {
        let Ok(mut handle) = tokio::fs::File::open(&entry.file).await else {
            return 0;
        };
        if handle.seek(SeekFrom::Start(state.offset)).await.is_err() {
            return 0;
        }
        let size = usize::try_from(chunk_bytes.min(want)).unwrap_or(usize::MAX);
        let mut buffer = vec![0_u8; size];
        let mut read = 0_u64;
        while read < want {
            let length =
                usize::try_from(want - read).map_or(buffer.len(), |left| left.min(buffer.len()));
            let Ok(got) = handle.read(&mut buffer[..length]).await else {
                break;
            };
            if got == 0 {
                break;
            }
            state.offset += got as u64;
            read += got as u64;
            let mut bytes = std::mem::take(&mut state.carry);
            bytes.extend_from_slice(&buffer[..got]);
            state.carry = self.consume(bytes);
        }
        read
    }

    /// Records every complete line in `bytes` and returns the unterminated tail.
    fn consume(&mut self, bytes: Vec<u8>) -> Vec<u8> {
        let Some(end) = bytes.iter().rposition(|byte| *byte == b'\n') else {
            return bytes;
        };
        for line in String::from_utf8_lossy(&bytes[..end]).split('\n') {
            if let Some(entry) = parse_claude_usage_line(line) {
                self.record(&entry);
            }
        }
        bytes[end + 1..].to_vec()
    }

    fn record(&mut self, entry: &UsageEntry) {
        if !self.seen.insert(entry.key.clone()) {
            return;
        }
        let bucket = self
            .buckets
            .entry(entry.session_id.clone())
            .or_default()
            .entry(local_day_key(entry.timestamp_ms))
            .or_default();
        bucket.requests += 1;
        bucket.tokens.add(entry.tokens);
        self.last_ms = self.last_ms.max(entry.timestamp_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::TempDir;
    use super::*;

    const NOON: &str = "2026-01-05T12:00:00.000Z";
    const NOON_MS: i64 = 1_767_614_400_000;

    fn line(id: &str, request: &str, session: &str, input: u32) -> String {
        json!({
            "type": "assistant",
            "sessionId": session,
            "requestId": request,
            "timestamp": NOON,
            "message": {"id": id, "usage": {
                "input_tokens": input, "output_tokens": 5,
                "cache_read_input_tokens": 100, "cache_creation_input_tokens": 1
            }}
        })
        .to_string()
    }

    fn names(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    fn options(dir: &Path) -> ScanOptions {
        ScanOptions {
            projects_dir: dir.to_path_buf(),
            min_mtime_ms: 0.0,
            window_min_mtime_ms: 0.0,
            budget_bytes: 1 << 30,
            chunk_bytes: 4096,
        }
    }

    fn requests(scanner: &Scanner) -> u64 {
        scanner
            .buckets()
            .values()
            .flat_map(BTreeMap::values)
            .map(|bucket| bucket.requests)
            .sum()
    }

    #[test]
    fn line_should_read_the_buckets_session_time_and_key() {
        assert_eq!(
            parse_claude_usage_line(&line("m1", "r1", "s1", 10)),
            Some(UsageEntry {
                key: "m1:r1".to_owned(),
                session_id: "s1".to_owned(),
                timestamp_ms: NOON_MS,
                tokens: Tokens {
                    input: 10.0,
                    output: 5.0,
                    cache_read: 100.0,
                    cache_write: 1.0
                },
            })
        );
    }

    #[test]
    fn line_should_ignore_a_user_record() {
        assert_eq!(
            parse_claude_usage_line(r#"{"type":"user","message":{"usage":{}}}"#),
            None
        );
    }

    #[test]
    fn line_should_ignore_malformed_json() {
        assert_eq!(
            parse_claude_usage_line(r#"{"type":"assistant","usage": {{"#),
            None
        );
    }

    #[test]
    fn line_should_ignore_all_zero_synthetic_usage() {
        let zero = json!({"type": "assistant", "sessionId": "s", "timestamp": NOON, "message": {"id": "m", "usage": {"input_tokens": 0}}});
        assert_eq!(parse_claude_usage_line(&zero.to_string()), None);
    }

    #[test]
    fn line_should_ignore_a_record_without_a_message_id() {
        assert_eq!(parse_claude_usage_line(&line("", "r", "s", 1)), None);
    }

    #[test]
    fn line_should_ignore_an_unreadable_timestamp() {
        let bad = line("m", "r", "s", 1).replace(NOON, "yesterday");
        assert_eq!(parse_claude_usage_line(&bad), None);
    }

    #[test]
    fn line_should_key_a_record_without_a_request_id_by_the_message_alone() {
        let text = line("m", "", "s", 1);
        assert_eq!(
            parse_claude_usage_line(&text).map(|entry| entry.key),
            Some("m:".to_owned())
        );
    }

    #[test]
    fn session_accounts_should_read_both_shapes_and_drop_the_rest() {
        let text = r#"{"s1":{"acc":"2","pid":1},"s2":3,"s3":"x","s4":{"acc":"07"},"s5":null}"#;
        let mut found: Vec<(String, String)> = parse_session_accounts(text).into_iter().collect();
        found.sort();
        assert_eq!(
            found,
            [("s1", "2"), ("s2", "3"), ("s4", "7")].map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
    }

    #[test]
    fn session_accounts_should_map_nothing_for_a_malformed_file() {
        assert!(parse_session_accounts("{oops").is_empty());
    }

    #[test]
    fn session_accounts_should_map_nothing_for_an_array() {
        assert!(parse_session_accounts("[1,2]").is_empty());
    }

    #[test]
    fn home_names_should_list_accounts_numerically_from_file_names() {
        let list = names(&[
            ".claude-acc10.xml",
            ".claude-acc2.xml",
            ".claude-acc.xml",
            "other",
            ".claude-acc3.xml.bak",
            ".claude-acc02.xml",
        ]);
        assert_eq!(accounts_from_home_names(&list), ["2", "2", "10"]);
    }

    fn day(requests: u64, input: f64) -> DayBucket {
        DayBucket {
            requests,
            tokens: Tokens {
                input,
                ..Tokens::default()
            },
        }
    }

    fn buckets() -> Buckets {
        let mut buckets = Buckets::new();
        buckets
            .entry("s1".to_owned())
            .or_default()
            .insert("2026-01-05".to_owned(), day(2, 30.0));
        buckets
            .entry("s1".to_owned())
            .or_default()
            .insert("2025-12-31".to_owned(), day(9, 99.0));
        buckets
            .entry("s2".to_owned())
            .or_default()
            .insert("2026-01-05".to_owned(), day(1, 4.0));
        buckets
    }

    #[test]
    fn accounts_should_map_sessions_keep_idle_accounts_and_put_unmapped_last() {
        let map: HashMap<String, String> = [("s1".to_owned(), "2".to_owned())].into();
        let rows = build_claude_accounts(&buckets(), &map, &names(&["1", "2"]), "2026-01-01");
        assert_eq!(
            rows,
            [
                json!({"account": "1", "sessions": 0, "requests": 0, "tokens": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0}, "daily": []}),
                json!({"account": "2", "sessions": 1, "requests": 2,
                    "tokens": {"input": 30, "output": 0, "cacheRead": 0, "cacheWrite": 0},
                    "daily": [{"day": "2026-01-05", "requests": 2, "tokens": {"input": 30, "output": 0, "cacheRead": 0, "cacheWrite": 0}}]}),
                json!({"sessions": 1, "requests": 1,
                    "tokens": {"input": 4, "output": 0, "cacheRead": 0, "cacheWrite": 0},
                    "daily": [{"day": "2026-01-05", "requests": 1, "tokens": {"input": 4, "output": 0, "cacheRead": 0, "cacheWrite": 0}}]}),
            ]
        );
    }

    #[test]
    fn accounts_should_leave_out_an_unmapped_row_that_used_nothing() {
        let rows = build_claude_accounts(
            &Buckets::new(),
            &HashMap::new(),
            &names(&["1"]),
            "2026-01-01",
        );
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn accounts_should_sort_by_account_number_not_text() {
        let rows = build_claude_accounts(
            &Buckets::new(),
            &HashMap::new(),
            &names(&["10", "2"]),
            "2026-01-01",
        );
        let accounts: Vec<&str> = rows
            .iter()
            .filter_map(|row| row["account"].as_str())
            .collect();
        assert_eq!(accounts, ["2", "10"]);
    }

    #[tokio::test]
    async fn scan_should_answer_an_empty_complete_pass_when_the_folder_does_not_exist() {
        let dir = TempDir::new();
        let progress = Scanner::default()
            .scan(&options(&dir.path().join("none")), 3)
            .await;
        assert_eq!(
            progress,
            Progress {
                complete: true,
                scanned_bytes: 0,
                total_bytes: 0
            }
        );
    }

    #[tokio::test]
    async fn scan_should_count_a_message_written_on_several_lines_or_files_once() {
        let dir = TempDir::new();
        let a = line("m1", "r1", "s1", 10);
        std::fs::write(dir.path().join("a.jsonl"), format!("{a}\n{a}\n")).unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub").join("b.jsonl"), format!("{a}\n")).unwrap();
        let mut scanner = Scanner::default();
        scanner.scan(&options(dir.path()), 3).await;
        assert_eq!(requests(&scanner), 1);
    }

    #[tokio::test]
    async fn scan_should_read_only_appended_bytes_and_finish_a_split_line() {
        let dir = TempDir::new();
        let file = dir.path().join("a.jsonl");
        let (first, second) = (line("m1", "r1", "s1", 1), line("m2", "r2", "s1", 2));
        let (head, tail) = second.split_at(20);
        std::fs::write(&file, format!("{first}\n{head}")).unwrap();
        let mut scanner = Scanner::default();
        scanner.scan(&options(dir.path()), 3).await;
        std::fs::write(&file, format!("{first}\n{head}{tail}\n")).unwrap();
        scanner.scan(&options(dir.path()), 3).await;
        assert_eq!(requests(&scanner), 2);
    }

    #[tokio::test]
    async fn scan_should_start_a_shrunk_file_over_without_counting_twice() {
        let dir = TempDir::new();
        let file = dir.path().join("a.jsonl");
        let (a, b) = (line("m1", "r1", "s1", 1), line("m2", "r2", "s1", 2));
        std::fs::write(&file, format!("{a}\n{b}\n")).unwrap();
        let mut scanner = Scanner::default();
        scanner.scan(&options(dir.path()), 3).await;
        std::fs::write(&file, format!("{a}\n")).unwrap();
        scanner.scan(&options(dir.path()), 3).await;
        assert_eq!(requests(&scanner), 2);
    }

    #[tokio::test]
    async fn scan_should_stop_at_the_budget_and_finish_on_a_later_pass() {
        let dir = TempDir::new();
        let (a, b) = (line("m1", "r1", "s1", 1), line("m2", "r2", "s1", 2));
        std::fs::write(dir.path().join("a.jsonl"), format!("{a}\n")).unwrap();
        std::fs::write(dir.path().join("b.jsonl"), format!("{b}\n")).unwrap();
        let mut scanner = Scanner::default();
        let tight = ScanOptions {
            budget_bytes: 10,
            chunk_bytes: 10,
            ..options(dir.path())
        };
        let first = scanner.scan(&tight, 3).await;
        let second = scanner.scan(&options(dir.path()), 3).await;
        assert_eq!(
            (first.complete, second.complete, requests(&scanner)),
            (false, true, 2)
        );
    }

    #[tokio::test]
    async fn scan_should_never_open_a_transcript_older_than_the_oldest_window() {
        let dir = TempDir::new();
        std::fs::write(
            dir.path().join("a.jsonl"),
            format!("{}\n", line("m1", "r1", "s1", 1)),
        )
        .unwrap();
        let mut scanner = Scanner::default();
        let future = ScanOptions {
            min_mtime_ms: 4_000_000_000_000.0,
            ..options(dir.path())
        };
        let progress = scanner.scan(&future, 3).await;
        assert_eq!((progress.total_bytes, requests(&scanner)), (0, 0));
    }

    #[tokio::test]
    async fn scan_should_report_the_newest_request_time() {
        let dir = TempDir::new();
        std::fs::write(
            dir.path().join("a.jsonl"),
            format!("{}\n", line("m1", "r1", "s1", 1)),
        )
        .unwrap();
        let mut scanner = Scanner::default();
        scanner.scan(&options(dir.path()), 3).await;
        assert_eq!(scanner.last_activity_ms(), Some(NOON_MS));
    }

    #[tokio::test]
    async fn scan_should_not_look_deeper_than_the_depth_limit() {
        let dir = TempDir::new();
        let deep = dir.path().join("x").join("y");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(
            deep.join("a.jsonl"),
            format!("{}\n", line("m1", "r1", "s1", 1)),
        )
        .unwrap();
        let mut scanner = Scanner::default();
        scanner.scan(&options(dir.path()), 1).await;
        assert_eq!(requests(&scanner), 0);
    }
}

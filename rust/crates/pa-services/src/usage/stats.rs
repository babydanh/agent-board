//! omp's token history for a chosen window, read from `~/.omp/stats.db`
//! (`ompStatsDb.ts`). The database is opened read-only and never written. Its
//! hourly `message_rollup` is summed with the formulas OMP itself uses (cache
//! rate, cache savings, averages); the series are drawn per LOCAL day.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value, json};

use super::clock::{iso_from_epoch_ms, iso_from_ms, local_day_start_ms, window_start_ms};
use super::error::{Code, UsageError};
use super::fields::num;

/// `LEDGER_SQLITE_BUSY_TIMEOUT_MS`: how long a read waits for a writer.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// `UsageStatsRequestMessage['range']`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Range {
    Week,
    Month,
    All,
}

/// The numeric columns of `message_rollup`, in the order of `Row::numbers`.
const NUMBER_COLUMNS: [&str; 22] = [
    "requests",
    "failed",
    "input_tokens",
    "output_tokens",
    "cache_read_tokens",
    "cache_write_tokens",
    "total_tokens",
    "premium_requests",
    "cost_total",
    "cost_input",
    "cost_output",
    "cost_cache_read",
    "cost_cache_write",
    "unpriced",
    "cached_prompt_cost",
    "no_cache_input_cost",
    "duration_sum",
    "duration_n",
    "ttft_sum",
    "ttft_n",
    "tps_sum",
    "tps_n",
];

/// Indexes into `Row::numbers`.
mod col {
    pub(super) const REQUESTS: usize = 0;
    pub(super) const FAILED: usize = 1;
    pub(super) const INPUT: usize = 2;
    pub(super) const OUTPUT: usize = 3;
    pub(super) const CACHE_READ: usize = 4;
    pub(super) const CACHE_WRITE: usize = 5;
    pub(super) const TOTAL_TOKENS: usize = 6;
    pub(super) const PREMIUM: usize = 7;
    pub(super) const COST_TOTAL: usize = 8;
    pub(super) const COST_INPUT: usize = 9;
    pub(super) const COST_OUTPUT: usize = 10;
    pub(super) const COST_CACHE_READ: usize = 11;
    pub(super) const COST_CACHE_WRITE: usize = 12;
    pub(super) const UNPRICED: usize = 13;
    pub(super) const CACHED_PROMPT_COST: usize = 14;
    pub(super) const NO_CACHE_INPUT_COST: usize = 15;
    pub(super) const DURATION_SUM: usize = 16;
    pub(super) const DURATION_N: usize = 17;
    pub(super) const TTFT_SUM: usize = 18;
    pub(super) const TTFT_N: usize = 19;
    pub(super) const TPS_SUM: usize = 20;
    pub(super) const TPS_N: usize = 21;
}

/// One `message_rollup` row. A numeric column that is not a number reads as 0 (`first_ts` and
/// `last_ts`: absent), a text column that is not text as empty.
#[derive(Debug, Clone, Default)]
pub(crate) struct Row {
    pub(crate) bucket: f64,
    pub(crate) model: String,
    pub(crate) provider: String,
    pub(crate) folder: String,
    pub(crate) agent_type: String,
    pub(crate) numbers: [f64; 22],
    pub(crate) first_ts: Option<f64>,
    pub(crate) last_ts: Option<f64>,
}

impl Range {
    /// The range a request names.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "7d" => Some(Self::Week),
            "30d" => Some(Self::Month),
            "all" => Some(Self::All),
            _ => None,
        }
    }

    /// The wire name.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Week => "7d",
            Self::Month => "30d",
            Self::All => "all",
        }
    }

    /// Days the window covers; `None` for all of the history.
    pub(crate) fn days(self) -> Option<i64> {
        match self {
            Self::Week => Some(7),
            Self::Month => Some(30),
            Self::All => None,
        }
    }
}

/// Column sums of a group of rows.
#[derive(Clone)]
struct Sums {
    numbers: [f64; 22],
    first_ts: f64,
    last_ts: f64,
}

impl Sums {
    fn new() -> Self {
        Self {
            numbers: [0.0; 22],
            first_ts: f64::INFINITY,
            last_ts: 0.0,
        }
    }

    fn add(&mut self, row: &Row) {
        for (sum, value) in self.numbers.iter_mut().zip(row.numbers) {
            *sum += value;
        }
        if let Some(first) = row.first_ts.filter(|first| *first > 0.0) {
            self.first_ts = self.first_ts.min(first);
        }
        if let Some(last) = row.last_ts {
            self.last_ts = self.last_ts.max(last);
        }
    }

    fn get(&self, column: usize) -> f64 {
        self.numbers[column]
    }
}

/// Groups of rows under a key, each group summed. Keeps first-seen order.
struct Groups<K> {
    index: HashMap<String, usize>,
    items: Vec<(K, Sums)>,
}

impl<K> Groups<K> {
    fn new() -> Self {
        Self {
            index: HashMap::new(),
            items: Vec::new(),
        }
    }

    fn add(&mut self, id: String, key: impl FnOnce() -> K, row: &Row) {
        let at = *self.index.entry(id).or_insert_with(|| {
            self.items.push((key(), Sums::new()));
            self.items.len() - 1
        });
        self.items[at].1.add(row);
    }
}

fn average(sum: f64, n: f64) -> Option<f64> {
    (n > 0.0).then(|| sum / n)
}

fn insert_some(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), value);
    }
}

fn iso_of(ms: f64) -> Option<Value> {
    iso_from_epoch_ms(Some(ms)).map(Value::from)
}

/// Totals the way `omp stats` computes them.
fn totals_of(sums: &Sums) -> Value {
    let requests = sums.get(col::REQUESTS);
    let failed = sums.get(col::FAILED);
    let input_side = sums.get(col::INPUT) + sums.get(col::CACHE_READ);
    let no_cache = sums.get(col::NO_CACHE_INPUT_COST);
    let mut out = Map::new();
    let mut put = |key: &str, value: f64| {
        out.insert(key.to_owned(), num(value));
    };
    put("totalRequests", requests);
    put("successfulRequests", requests - failed);
    put("failedRequests", failed);
    put(
        "errorRate",
        if requests > 0.0 {
            failed / requests
        } else {
            0.0
        },
    );
    put("totalInputTokens", sums.get(col::INPUT));
    put("totalOutputTokens", sums.get(col::OUTPUT));
    put("totalCacheReadTokens", sums.get(col::CACHE_READ));
    put("totalCacheWriteTokens", sums.get(col::CACHE_WRITE));
    put(
        "cacheRate",
        if input_side > 0.0 {
            sums.get(col::CACHE_READ) / input_side
        } else {
            0.0
        },
    );
    put(
        "cacheSavings",
        if no_cache > 0.0 {
            (no_cache - sums.get(col::CACHED_PROMPT_COST)) / no_cache
        } else {
            0.0
        },
    );
    put("totalCost", sums.get(col::COST_TOTAL));
    put("unpricedRequests", sums.get(col::UNPRICED));
    put("totalPremiumRequests", sums.get(col::PREMIUM));
    insert_some(
        &mut out,
        "avgDuration",
        average(sums.get(col::DURATION_SUM), sums.get(col::DURATION_N)).map(num),
    );
    insert_some(
        &mut out,
        "avgTtft",
        average(sums.get(col::TTFT_SUM), sums.get(col::TTFT_N)).map(num),
    );
    insert_some(
        &mut out,
        "avgTokensPerSecond",
        average(sums.get(col::TPS_SUM), sums.get(col::TPS_N)).map(num),
    );
    if sums.first_ts.is_finite() {
        insert_some(&mut out, "firstAt", iso_of(sums.first_ts));
    }
    if sums.last_ts > 0.0 {
        insert_some(&mut out, "lastAt", iso_of(sums.last_ts));
    }
    Value::Object(out)
}

fn by_requests_desc<K>(left: &(K, Sums), right: &(K, Sums)) -> std::cmp::Ordering {
    right
        .1
        .get(col::REQUESTS)
        .total_cmp(&left.1.get(col::REQUESTS))
}

struct ModelDay {
    day: i64,
    model: String,
    provider: String,
}

/// `aggregateRollup`: sums rollup rows into the stats reply body (pure, no SQLite).
#[expect(
    clippy::cast_possible_truncation,
    reason = "a bucket is epoch ms, far inside i64; a fraction of a ms is dropped as `new Date` does"
)]
pub(crate) fn aggregate_rollup(rows: &[Row]) -> Map<String, Value> {
    let mut overall = Sums::new();
    let mut models = Groups::<(String, String)>::new();
    let mut folders = Groups::<String>::new();
    let mut agents = Groups::<String>::new();
    let mut days = Groups::<i64>::new();
    let mut model_days = Groups::<ModelDay>::new();
    for row in rows {
        let day = local_day_start_ms(row.bucket as i64);
        overall.add(row);
        let (model, provider) = (&row.model, &row.provider);
        models.add(
            format!("{model}\0{provider}"),
            || (model.clone(), provider.clone()),
            row,
        );
        folders.add(row.folder.clone(), || row.folder.clone(), row);
        let agent = || {
            if row.agent_type.is_empty() {
                "main".to_owned()
            } else {
                row.agent_type.clone()
            }
        };
        agents.add(row.agent_type.clone(), agent, row);
        days.add(day.to_string(), || day, row);
        let model_day = || ModelDay {
            day,
            model: model.clone(),
            provider: provider.clone(),
        };
        model_days.add(format!("{day}\0{model}\0{provider}"), model_day, row);
    }
    days.items.sort_by_key(|(key, _)| *key);
    model_days.items.sort_by_key(|(key, _)| key.day);
    models.items.sort_by(by_requests_desc);
    folders.items.sort_by(by_requests_desc);
    let mut body = Map::new();
    body.insert("overall".to_owned(), totals_of(&overall));
    body.insert(
        "byModel".to_owned(),
        Value::Array(models.items.iter().map(model_row).collect()),
    );
    body.insert(
        "byFolder".to_owned(),
        Value::Array(folders.items.iter().map(folder_row).collect()),
    );
    body.insert(
        "byAgentType".to_owned(),
        Value::Array(agents.items.iter().map(agent_row).collect()),
    );
    body.insert(
        "timeSeries".to_owned(),
        Value::Array(days.items.iter().map(time_point).collect()),
    );
    body.insert(
        "modelPerformanceSeries".to_owned(),
        Value::Array(model_days.items.iter().map(performance_point).collect()),
    );
    body.insert(
        "costSeries".to_owned(),
        Value::Array(model_days.items.iter().map(cost_point).collect()),
    );
    body
}

fn model_row((key, sums): &((String, String), Sums)) -> Value {
    json!({"model": key.0, "provider": key.1, "totals": totals_of(sums)})
}

fn folder_row((folder, sums): &(String, Sums)) -> Value {
    json!({"folder": folder, "totals": totals_of(sums)})
}

fn agent_row((agent_type, sums): &(String, Sums)) -> Value {
    json!({
        "agentType": agent_type,
        "totalRequests": num(sums.get(col::REQUESTS)),
        "totalInputTokens": num(sums.get(col::INPUT)),
        "totalOutputTokens": num(sums.get(col::OUTPUT)),
        "totalCacheReadTokens": num(sums.get(col::CACHE_READ)),
        "totalCacheWriteTokens": num(sums.get(col::CACHE_WRITE)),
        "totalCost": num(sums.get(col::COST_TOTAL)),
    })
}

fn time_point((day, sums): &(i64, Sums)) -> Value {
    json!({
        "timestamp": iso_from_ms(*day),
        "requests": num(sums.get(col::REQUESTS)),
        "errors": num(sums.get(col::FAILED)),
        "tokens": num(sums.get(col::TOTAL_TOKENS)),
        "cost": num(sums.get(col::COST_TOTAL)),
    })
}

fn performance_point((key, sums): &(ModelDay, Sums)) -> Value {
    let mut out = Map::new();
    out.insert("timestamp".to_owned(), iso_from_ms(key.day).into());
    out.insert("model".to_owned(), key.model.clone().into());
    out.insert("provider".to_owned(), key.provider.clone().into());
    out.insert("requests".to_owned(), num(sums.get(col::REQUESTS)));
    insert_some(
        &mut out,
        "avgTtft",
        average(sums.get(col::TTFT_SUM), sums.get(col::TTFT_N)).map(num),
    );
    insert_some(
        &mut out,
        "avgTokensPerSecond",
        average(sums.get(col::TPS_SUM), sums.get(col::TPS_N)).map(num),
    );
    Value::Object(out)
}

fn cost_point((key, sums): &(ModelDay, Sums)) -> Value {
    json!({
        "timestamp": iso_from_ms(key.day),
        "model": key.model,
        "provider": key.provider,
        "cost": num(sums.get(col::COST_TOTAL)),
        "costInput": num(sums.get(col::COST_INPUT)),
        "costOutput": num(sums.get(col::COST_OUTPUT)),
        "costCacheRead": num(sums.get(col::COST_CACHE_READ)),
        "costCacheWrite": num(sums.get(col::COST_CACHE_WRITE)),
        "requests": num(sums.get(col::REQUESTS)),
        "unpricedRequests": num(sums.get(col::UNPRICED)),
    })
}

/// The `SELECT` of the rollup rows of a window: the identity columns, the numeric ones, then the
/// first and last timestamps.
fn rollup_sql() -> String {
    format!(
        "SELECT bucket, model, provider, folder, agent_type, {}, first_ts, last_ts \
         FROM message_rollup WHERE bucket >= ? ORDER BY bucket",
        NUMBER_COLUMNS.join(", ")
    )
}

const LAST_ACTIVITY_SQL: &str = "SELECT MAX(last_ts) AS last_ts FROM message_rollup";

/// A SQLite value as `ompNumberField` sees it: a finite number, else nothing.
#[expect(
    clippy::cast_precision_loss,
    reason = "SQLite integers become JS numbers"
)]
fn number_of(value: ValueRef<'_>) -> Option<f64> {
    match value {
        ValueRef::Integer(whole) => Some(whole as f64),
        ValueRef::Real(real) => Some(real).filter(|real| real.is_finite()),
        _ => None,
    }
}

/// A SQLite value as `ompStringField` sees it: text, else empty.
fn text_of(value: ValueRef<'_>) -> String {
    match value {
        ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        _ => String::new(),
    }
}

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let mut out = Row {
        bucket: number_of(row.get_ref(0)?).unwrap_or(0.0),
        model: text_of(row.get_ref(1)?),
        provider: text_of(row.get_ref(2)?),
        folder: text_of(row.get_ref(3)?),
        agent_type: text_of(row.get_ref(4)?),
        ..Row::default()
    };
    for (at, number) in out.numbers.iter_mut().enumerate() {
        *number = number_of(row.get_ref(5 + at)?).unwrap_or(0.0);
    }
    out.first_ts = number_of(row.get_ref(5 + NUMBER_COLUMNS.len())?);
    out.last_ts = number_of(row.get_ref(6 + NUMBER_COLUMNS.len())?);
    Ok(out)
}

/// The rollup rows since `since_ms` and the newest activity of the whole table.
fn query(db_path: &Path, since_ms: f64) -> rusqlite::Result<(Vec<Row>, Option<f64>)> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(db_path, flags)?;
    db.busy_timeout(BUSY_TIMEOUT)?;
    let rows = db
        .prepare(&rollup_sql())?
        .query_map([since_ms], read_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let last = db.query_row(LAST_ACTIVITY_SQL, [], |row| Ok(number_of(row.get_ref(0)?)))?;
    Ok((rows, last))
}

/// `readOmpStatsDb`: the stats body for one window. A missing database is `usage_unavailable`;
/// a failed query is `usage_read_failed`. Blocking: run it off the async threads.
///
/// # Errors
/// As above.
#[expect(
    clippy::cast_precision_loss,
    reason = "epoch ms of a real date is far below 2^53"
)]
pub(crate) fn read_omp_stats_db(
    db_path: &Path,
    range: Range,
    now_ms: i64,
) -> Result<Map<String, Value>, UsageError> {
    if !db_path.exists() {
        return Err(UsageError::plain(
            Code::Unavailable,
            "Chưa có ~/.omp/stats.db: omp chưa ghi thống kê nào trên máy này.",
        ));
    }
    let since_ms = range.days().map(|days| window_start_ms(days, now_ms));
    let (rows, last_ts) =
        query(db_path, since_ms.map_or(0.0, |ms| ms as f64)).map_err(|error| {
            UsageError::plain(
                Code::ReadFailed,
                format!("Không đọc được ~/.omp/stats.db: {error}"),
            )
        })?;
    let mut body = Map::new();
    body.insert("range".to_owned(), range.as_str().into());
    insert_some(
        &mut body,
        "sinceAt",
        since_ms.map(|ms| iso_from_ms(ms).into()),
    );
    insert_some(
        &mut body,
        "lastActivityAt",
        last_ts.filter(|ts| *ts > 0.0).and_then(iso_of),
    );
    body.extend(aggregate_rollup(&rows));
    Ok(body)
}

#[cfg(test)]
mod tests {
    use rusqlite::types::Value as Sql;

    use super::super::testing::TempDir;
    use super::*;

    const T0: i64 = 1_790_914_741_315;
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;

    fn today_start() -> i64 {
        window_start_ms(1, T0)
    }

    /// Local midnight of the day before today (never 24 h arithmetic across a DST change).
    fn yesterday_start() -> i64 {
        local_day_start_ms(today_start() - HOUR * 12)
    }

    #[expect(clippy::cast_precision_loss, reason = "test epoch ms")]
    fn row(bucket: i64) -> Row {
        let mut numbers = [0.0; 22];
        let values = [
            (col::REQUESTS, 4.0),
            (col::FAILED, 1.0),
            (col::INPUT, 100.0),
            (col::OUTPUT, 50.0),
            (col::CACHE_READ, 300.0),
            (col::CACHE_WRITE, 20.0),
            (col::TOTAL_TOKENS, 470.0),
            (col::COST_TOTAL, 2.0),
            (col::COST_INPUT, 0.5),
            (col::COST_OUTPUT, 1.0),
            (col::COST_CACHE_READ, 0.25),
            (col::COST_CACHE_WRITE, 0.25),
            (col::CACHED_PROMPT_COST, 1.0),
            (col::NO_CACHE_INPUT_COST, 4.0),
            (col::DURATION_SUM, 800.0),
            (col::DURATION_N, 4.0),
            (col::TTFT_SUM, 400.0),
            (col::TTFT_N, 4.0),
            (col::TPS_SUM, 80.0),
            (col::TPS_N, 4.0),
        ];
        for (at, value) in values {
            numbers[at] = value;
        }
        Row {
            bucket: bucket as f64,
            model: "claude-x".to_owned(),
            provider: "anthropic".to_owned(),
            folder: "/w/app".to_owned(),
            agent_type: "main".to_owned(),
            numbers,
            first_ts: Some((bucket + 1000) as f64),
            last_ts: Some((bucket + 2000) as f64),
        }
    }

    fn write_db(path: &Path, rows: &[Row]) {
        let db = Connection::open(path).unwrap();
        let numeric: Vec<String> = NUMBER_COLUMNS
            .iter()
            .map(|name| format!("{name} REAL NOT NULL"))
            .collect();
        db.execute_batch(&format!(
            "CREATE TABLE message_rollup (bucket REAL NOT NULL, model TEXT NOT NULL, provider TEXT NOT NULL, \
             folder TEXT NOT NULL, agent_type TEXT NOT NULL, {}, first_ts REAL NOT NULL, last_ts REAL NOT NULL)",
            numeric.join(", ")
        ))
        .unwrap();
        let marks = vec!["?"; 5 + 22 + 2].join(", ");
        let mut insert = db
            .prepare(&format!("INSERT INTO message_rollup VALUES ({marks})"))
            .unwrap();
        for row in rows {
            let mut values = vec![
                Sql::Real(row.bucket),
                Sql::Text(row.model.clone()),
                Sql::Text(row.provider.clone()),
                Sql::Text(row.folder.clone()),
                Sql::Text(row.agent_type.clone()),
            ];
            values.extend(row.numbers.iter().map(|n| Sql::Real(*n)));
            values.push(Sql::Real(row.first_ts.unwrap_or(0.0)));
            values.push(Sql::Real(row.last_ts.unwrap_or(0.0)));
            insert.execute(rusqlite::params_from_iter(values)).unwrap();
        }
    }

    fn stats_db(rows: &[Row]) -> (TempDir, std::path::PathBuf) {
        let dir = TempDir::new();
        let path = dir.path().join("stats.db");
        write_db(&path, rows);
        (dir, path)
    }

    #[test]
    fn range_should_name_its_window() {
        let ranges = ["7d", "30d", "all", "1d"].map(Range::parse);
        assert_eq!(
            ranges.map(|r| r.map(|r| (r.as_str(), r.days()))),
            [
                Some(("7d", Some(7))),
                Some(("30d", Some(30))),
                Some(("all", None)),
                None
            ]
        );
    }

    #[test]
    fn overall_should_sum_with_the_formulas_omp_uses() {
        let body = aggregate_rollup(&[row(today_start() + HOUR), row(yesterday_start() + HOUR)]);
        let overall = &body["overall"];
        assert_eq!(
            (
                overall["totalRequests"].clone(),
                overall["successfulRequests"].clone(),
                overall["failedRequests"].clone(),
                overall["errorRate"].clone(),
                overall["totalInputTokens"].clone(),
                overall["cacheRate"].clone(),
                overall["cacheSavings"].clone(),
                overall["totalCost"].clone(),
            ),
            (
                json!(8),
                json!(6),
                json!(2),
                json!(0.25),
                json!(200),
                json!(0.75),
                json!(0.75),
                json!(4)
            )
        );
    }

    #[test]
    fn overall_should_average_durations_ttft_and_speed() {
        let body = aggregate_rollup(&[row(today_start() + HOUR), row(yesterday_start() + HOUR)]);
        let overall = &body["overall"];
        assert_eq!(
            (
                overall["avgDuration"].clone(),
                overall["avgTtft"].clone(),
                overall["avgTokensPerSecond"].clone()
            ),
            (json!(200), json!(100), json!(20))
        );
    }

    #[test]
    fn overall_should_name_the_first_and_last_instants() {
        let first = yesterday_start() + HOUR;
        let body = aggregate_rollup(&[row(today_start() + HOUR), row(first)]);
        assert_eq!(
            (
                body["overall"]["firstAt"].clone(),
                body["overall"]["lastAt"].clone()
            ),
            (
                json!(iso_from_ms(first + 1000)),
                json!(iso_from_ms(today_start() + HOUR + 2000))
            )
        );
    }

    #[test]
    fn overall_of_no_rows_should_be_zero_without_averages_or_instants() {
        let overall = aggregate_rollup(&[])["overall"].clone();
        assert_eq!(
            (
                overall["totalRequests"].clone(),
                overall["errorRate"].clone(),
                overall.get("avgTtft").cloned(),
                overall.get("firstAt").cloned()
            ),
            (json!(0), json!(0), None, None)
        );
    }

    #[test]
    fn by_model_should_list_the_busiest_first() {
        let mut busy = row(today_start() + HOUR);
        busy.model = "gpt-y".to_owned();
        busy.numbers[col::REQUESTS] = 9.0;
        let body = aggregate_rollup(&[row(today_start() + HOUR), busy]);
        let models: Vec<&str> = body["byModel"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["model"].as_str().unwrap())
            .collect();
        assert_eq!(models, ["gpt-y", "claude-x"]);
    }

    #[test]
    fn by_agent_type_should_call_an_empty_agent_type_main() {
        let mut blank = row(today_start() + HOUR);
        blank.agent_type = String::new();
        let body = aggregate_rollup(&[blank]);
        assert_eq!(body["byAgentType"][0]["agentType"], "main");
    }

    #[test]
    fn by_folder_should_sum_a_folder_across_rows() {
        let body = aggregate_rollup(&[row(today_start() + HOUR), row(today_start() + 2 * HOUR)]);
        assert_eq!(body["byFolder"][0]["totals"]["totalRequests"], 8);
    }

    #[test]
    fn time_series_should_have_one_point_per_local_day_oldest_first() {
        let rows = [
            row(today_start() + HOUR),
            row(today_start() + 2 * HOUR),
            row(yesterday_start() + HOUR),
        ];
        let body = aggregate_rollup(&rows);
        assert_eq!(
            body["timeSeries"],
            json!([
                {"timestamp": iso_from_ms(yesterday_start()), "requests": 4, "errors": 1, "tokens": 470, "cost": 2},
                {"timestamp": iso_from_ms(today_start()), "requests": 8, "errors": 2, "tokens": 940, "cost": 4},
            ])
        );
    }

    #[test]
    fn cost_series_should_have_one_point_per_day_and_model() {
        let rows = [row(today_start() + HOUR), row(yesterday_start() + HOUR)];
        assert_eq!(
            aggregate_rollup(&rows)["costSeries"]
                .as_array()
                .map(Vec::len),
            Some(2)
        );
    }

    #[test]
    fn performance_series_should_carry_the_average_ttft_of_its_day() {
        let rows = [row(today_start() + HOUR), row(today_start() + 2 * HOUR)];
        let point = &aggregate_rollup(&rows)["modelPerformanceSeries"][0];
        assert_eq!(
            (point["requests"].clone(), point["avgTtft"].clone()),
            (json!(8), json!(100))
        );
    }

    #[test]
    fn read_should_be_unavailable_when_the_database_is_missing() {
        let dir = TempDir::new();
        let error = read_omp_stats_db(&dir.path().join("none.db"), Range::Week, T0).unwrap_err();
        assert_eq!(error.code, Code::Unavailable);
    }

    #[test]
    fn read_should_sum_only_the_rows_inside_the_window() {
        let mut old = row(today_start() - 20 * DAY);
        old.numbers[col::REQUESTS] = 99.0;
        let (_dir, path) = stats_db(&[
            row(today_start() + HOUR),
            row(yesterday_start() + HOUR),
            old,
        ]);
        let body = read_omp_stats_db(&path, Range::Week, T0).unwrap();
        assert_eq!(body["overall"]["totalRequests"], 8);
    }

    #[test]
    fn read_should_name_the_window_start_and_the_last_activity() {
        let (_dir, path) = stats_db(&[row(today_start() + HOUR)]);
        let body = read_omp_stats_db(&path, Range::Week, T0).unwrap();
        assert_eq!(
            (
                body["range"].clone(),
                body["sinceAt"].clone(),
                body["lastActivityAt"].clone()
            ),
            (
                json!("7d"),
                json!(iso_from_ms(window_start_ms(7, T0))),
                json!(iso_from_ms(today_start() + HOUR + 2000))
            )
        );
    }

    #[test]
    fn read_should_take_the_whole_history_for_all_and_leave_out_the_window_start() {
        let (_dir, path) = stats_db(&[row(today_start() - 20 * DAY)]);
        let body = read_omp_stats_db(&path, Range::All, T0).unwrap();
        assert_eq!(
            (
                body["overall"]["totalRequests"].clone(),
                body.get("sinceAt").cloned()
            ),
            (json!(4), None)
        );
    }

    #[test]
    fn read_should_keep_the_last_activity_of_an_empty_window() {
        let old = today_start() - 20 * DAY;
        let (_dir, path) = stats_db(&[row(old)]);
        let body = read_omp_stats_db(&path, Range::Week, T0).unwrap();
        assert_eq!(
            (
                body["overall"]["totalRequests"].clone(),
                body["lastActivityAt"].clone()
            ),
            (json!(0), json!(iso_from_ms(old + 2000)))
        );
    }

    #[test]
    fn read_should_fail_as_a_read_failure_when_the_table_is_missing() {
        let dir = TempDir::new();
        let path = dir.path().join("stats.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE other (x)")
            .unwrap();
        let error = read_omp_stats_db(&path, Range::Week, T0).unwrap_err();
        assert_eq!(error.code, Code::ReadFailed);
        assert!(
            error
                .message
                .starts_with("Không đọc được ~/.omp/stats.db: "),
            "{}",
            error.message
        );
    }

    #[test]
    fn read_should_not_modify_the_database() {
        let (_dir, path) = stats_db(&[row(today_start() + HOUR)]);
        let before = std::fs::read(&path).unwrap();
        read_omp_stats_db(&path, Range::All, T0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

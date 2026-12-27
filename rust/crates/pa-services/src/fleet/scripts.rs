//! The fixed shell the board runs on a cloud machine and the parsers of what it prints
//! (`hubFallback.ts`, `machineCooldown.ts`, `imageUpload.ts`, `lavishDelete.ts`,
//! `sessionRestart.ts`, `taskClean.ts`, `paneAsk.ts`, `panePrompts.ts`). Names never
//! reach a script's code: they are passed as `$1` or checked against a strict pattern first.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::consts::{PEEK_MARKER, PEEK_TAIL_LINES, PROMPT_COUNT, PROMPT_MAX_CHARS, is_session};
use super::js::{number, round, slice_utf16};
use crate::library::jsre::{WS, re, trim_js};

/// `TMUX_PANES_SCRIPT`.
pub(crate) const TMUX_PANES_SCRIPT: &str = "tmux list-panes -a -F '#{session_name}|#{session_attached}|#{session_activity}|#{pane_current_path}' 2>/dev/null || true";
/// `PANE_PEEK_SCRIPT`.
pub(crate) const PANE_PEEK_SCRIPT: &str = r#"tmux list-sessions -F '#{session_name}' 2>/dev/null | while IFS= read -r s; do echo "@@BOARD-PEEK@@ $s"; tmux capture-pane -p -t "=$s:" 2>/dev/null | tail -n 60; done"#;
/// `PANE_PROMPTS_SCRIPT`.
pub(crate) const PANE_PROMPTS_SCRIPT: &str = r#"tmux list-sessions -F '#{session_name}' 2>/dev/null | while IFS= read -r s; do
  echo "@@BOARD-PROMPTS@@ $s"
  d=$(tmux display-message -p -t "=$s:" '#{pane_current_path}' 2>/dev/null)
  python3 - "$d" 2>/dev/null <<'PY'
import sys, os, re, json, glob
cwd = sys.argv[1] if len(sys.argv) > 1 else ''
base = os.path.expanduser('~/.claude/projects/') + re.sub(r'[^A-Za-z0-9]', '-', cwd)
files = sorted(glob.glob(base + '/*.jsonl'), key=os.path.getmtime, reverse=True)[:1]
out = []
for path in files:
    with open(path, 'rb') as f:
        f.seek(0, 2)
        size = f.tell()
        f.seek(max(0, size - 400000))
        lines = f.read().decode('utf-8', 'replace').splitlines()
    for line in reversed(lines):
        try:
            rec = json.loads(line)
        except Exception:
            continue
        if rec.get('type') != 'user' or rec.get('isSidechain') or rec.get('isMeta'):
            continue
        c = (rec.get('message') or {}).get('content')
        if isinstance(c, list):
            c = ' '.join(b.get('text', '') for b in c if isinstance(b, dict) and b.get('type') == 'text')
        if not isinstance(c, str):
            continue
        c = ' '.join(c.split())
        if not c or c.startswith('<'):
            continue
        out.append(c[:300])
        if len(out) == 5:
            break
for t in out:
    print('P ' + json.dumps(t, ensure_ascii=False))
PY
done
"#;
const PANE_PROMPTS_MARKER: &str = "@@BOARD-PROMPTS@@";
/// `LAVISH_DELETE_SCRIPT`.
pub(crate) const LAVISH_DELETE_SCRIPT: &str = r#"set -u
key="$1"
state="$HOME/.lavish-axi/state.json"
if [ ! -f "$state" ]; then echo "OK $key (may khong co Lavish)"; exit 0; fi
file=$(node -e 'const s=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8"));const e=(s.sessions||{})[process.argv[2]];process.stdout.write(e&&typeof e.file==="string"?e.file:"")' "$state" "$key") || { echo "So Lavish bi hong"; exit 3; }
if [ -z "$file" ]; then echo "OK $key (khong con trong Lavish)"; exit 0; fi
case "$file" in *..*|*[!A-Za-z0-9._:/-]*) echo "Duong dan Lavish khong hop le"; exit 3 ;; esac
case "$file" in */.lavish/*.html) ;; *) echo "Tu choi: trang Lavish phai nam trong thu muc .lavish"; exit 3 ;; esac
timeout 20 lavish-axi end "$file" >/dev/null 2>&1 || true
rm -f -- "$file" || { echo "Khong xoa duoc trang Lavish"; exit 3; }
echo "OK $key $file"
"#;
/// `SESSION_RESTART_SCRIPT`.
pub(crate) const SESSION_RESTART_SCRIPT: &str = r#"set -u
slug="$1"
tmux has-session -t "=$slug" 2>/dev/null || { echo "Khong co phien $slug tren may"; exit 4; }
pane_pid="$(tmux list-panes -t "=$slug:" -F '#{pane_pid}' | head -1)"
find_claude() {
  for p in "$pane_pid" $(pgrep -P "$pane_pid" 2>/dev/null); do
    first="$(tr '\0' '\n' < "/proc/$p/cmdline" 2>/dev/null | head -1)"
    [ "${first##*/}" = claude ] && { echo "$p"; return 0; }
  done
  return 1
}
pid="$(find_claude)" || { echo "Phien $slug khong chay Claude"; exit 4; }
uuid="$(tr '\0' '\n' < "/proc/$pid/cmdline" | awk 'f { print; exit } $0 == "--session-id" || $0 == "--resume" { f = 1 }')"
case "$uuid" in ????????-????-????-????-????????????) ;; *) echo "Khong doc duoc ma hoi thoai cua Claude"; exit 5 ;; esac
case "$uuid" in *[!0-9a-f-]*) echo "Ma hoi thoai khong hop le"; exit 5 ;; esac
cwd="$(readlink "/proc/$pid/cwd")"
case "$cwd" in ""|*[!A-Za-z0-9._/-]*) echo "Thu muc cua Claude khong hop le"; exit 5 ;; esac
transcript="$(ls -t "$HOME"/.claude/projects/*/"$uuid".jsonl 2>/dev/null | head -1)"
[ -n "$transcript" ] || { echo "Khong thay file hoi thoai de mo lai"; exit 5; }
[ $(( $(date +%s) - $(stat -c %Y "$transcript") )) -ge 30 ] || { echo "Claude vua ghi hoi thoai trong 30 giay, co the dang lam viec: doi xong roi thu lai"; exit 6; }
kill -TERM "$pid"
for _ in 1 2 3 4 5 6 7 8 9 10; do kill -0 "$pid" 2>/dev/null || break; sleep 1; done
kill -0 "$pid" 2>/dev/null && { echo "Claude khong chiu dung (da gui SIGTERM)"; exit 3; }
# The mark that an agent reads this pane: nothing is typed into a session without it.
again="tmux set-option -t '$slug' @cloud_agent 1; claude --resume $uuid; tmux set-option -u -t '$slug' @cloud_agent"
if tmux has-session -t "=$slug" 2>/dev/null; then
  tmux send-keys -t "=$slug:" "cd '$cwd' && { $again; }" Enter
else
  tmux new-session -d -s "$slug" -c "$cwd" "$again"
  pane_pid="$(tmux list-panes -t "=$slug:" -F '#{pane_pid}' | head -1)"
fi
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
  sleep 1
  npid="$(find_claude)" && [ "$npid" != "$pid" ] && { echo "OK $slug"; exit 0; }
done
echo "Da tat Claude nhung chua thay no mo lai trong 15 giay: xem phien $slug"
exit 5
"#;
/// The folder a task works in, as cloud-giao noted it; `GONE` when it is not there any more.
pub(crate) const TASK_FOLDER_SCRIPT: &str = r#"set -u
cwd="$(sed -n 's/^ *"cwd": "\(.*\)",*$/\1/p' "$HOME/.cloud-viec/$1.json" 2>/dev/null | head -n 1)"
case "$cwd" in /*) [ -d "$cwd" ] && { echo "OK $cwd"; exit 0; } ;; esac
echo GONE
"#;
/// What a machine lacks to take work of a repository; `$1` is its folder name. Nothing is changed.
pub(crate) const TASK_READY_SCRIPT: &str = r#"set -u
root="${CLOUD_ROOT:-/data/home}"
miss() { echo "MISS $1"; exit 0; }
giao=$(command -v cloud-giao) || miss giao
grep -q -- '--check' "$giao" && grep -q -- '--tail' "$giao" && grep -q -- '--don' "$giao" || miss old
cloud-giao --check >/dev/null 2>&1 || miss tools
# Only the exit code: what it prints names the account.
claude auth status >/dev/null 2>&1 || miss login
[ -d "$root/$1/.git" ] || miss repo
free=$(df -Pk "$root" | awk 'NR==2 {print $4}')
[ "${free:-0}" -gt "${CLOUD_MIN_FREE_KB:-1048576}" ] || miss disk
echo READY
"#;

/// `TASK_CLEAN_SCRIPT`.
pub(crate) const TASK_CLEAN_SCRIPT: &str = r#"set -u
slug="$1"
f="$HOME/.cloud-viec/$slug.json"
if [ ! -f "$f" ]; then
  if tmux has-session -t "=$slug" 2>/dev/null; then
    tmux kill-session -t "=$slug" 2>/dev/null || { echo "Khong tat duoc phien $slug"; exit 3; }
    echo "OK $slug (chi tat phien tmux, thu muc lam viec con nguyen)"; exit 0
  fi
  echo "OK $slug (khong con gi tren may)"; exit 0
fi
base="${CLOUD_WT_BASE:-/data/home/wt}"
cwd=$(node -e 'process.stdout.write(String(JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).cwd || ""))' "$f") || { echo "So viec bi hong"; exit 3; }
case "$cwd" in *..*|*[!A-Za-z0-9._:/-]*) echo "Duong dan viec khong hop le"; exit 3 ;; esac
case "$cwd" in "$base"/?*) ;; *) echo "Thu muc viec nam ngoai $base"; exit 3 ;; esac
trees=()
for w in "$cwd" "$cwd/backend" "$cwd/web" "$cwd/app"; do [ -e "$w/.git" ] && trees+=("$w"); done
for w in "${trees[@]}"; do
  if git -C "$w" status --porcelain 2>/dev/null | grep -qv ' \.tsc-cache/\?$'; then echo "Con file chua commit trong $w"; exit 7; fi
done
# Unpushed commits: refuse, unless the caller asked to save them first (mode "push"): only a cloud/* branch is ever pushed.
for w in "${trees[@]}"; do
  [ -z "$(git -C "$w" log --oneline -1 HEAD --not --remotes 2>/dev/null)" ] && continue
  [ "${2:-}" = push ] || { echo "Con commit chua push trong $w"; exit 7; }
  branch="$(git -C "$w" rev-parse --abbrev-ref HEAD)"
  case "$branch" in cloud/*) ;; *) echo "Con commit chua push tren nhanh $branch (chi tu day nhanh cloud/*)"; exit 7 ;; esac
  git -C "$w" push -q -u origin "$branch" >/dev/null 2>&1 || { echo "Khong day duoc nhanh $branch len GitHub"; exit 7; }
  [ -z "$(git -C "$w" log --oneline -1 HEAD --not --remotes 2>/dev/null)" ] || { echo "Con commit chua push trong $w"; exit 7; }
done
tmux kill-session -t "=$slug" 2>/dev/null || true
for w in "${trees[@]}"; do
  root="$(git -C "$w" rev-parse --path-format=absolute --git-common-dir)/.."
  branch="$(git -C "$w" rev-parse --abbrev-ref HEAD)"
  git -C "$root" worktree remove --force "$w" 2>/dev/null || { echo "Khong go duoc worktree $w"; exit 5; }
  case "$branch" in cloud/*) git -C "$root" branch -D "$branch" >/dev/null 2>&1 || true ;; esac
done
rm -f "$cwd/CLOUD-VIEC.md"; rmdir "$cwd" 2>/dev/null || true
# Claude Code keeps a trust entry in ~/.claude.json and a transcript folder per project path; both outlive the worktree.
# Only the exact paths of this task go (never a prefix: task "a" must not take task "a-b"). Best effort: the task itself is already removed.
HOME_DIR="$HOME" WT="$cwd" node -e '
const fs = require("fs"), wt = process.env.WT, home = process.env.HOME_DIR;
const mine = [wt, wt + "/backend", wt + "/web", wt + "/app"];
try {
  const p = home + "/.claude.json", c = JSON.parse(fs.readFileSync(p, "utf8"));
  const had = mine.filter((k) => c.projects && k in c.projects);
  if (had.length) { for (const k of had) delete c.projects[k]; fs.writeFileSync(p + ".tmp", JSON.stringify(c, null, 2), { mode: 0o600 }); fs.renameSync(p + ".tmp", p); }
} catch {}
for (const k of mine) {
  const name = k.replace(/[^A-Za-z0-9]/g, "-");
  if (name) { try { fs.rmSync(home + "/.claude/projects/" + name, { recursive: true, force: true }); } catch {} }
}' || true
rm -f "$f"
echo "OK $slug"
"#;

static IMAGE_NAME: LazyLock<Regex> =
    LazyLock::new(|| re(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.(?:png|jpg|gif|webp)$"));
static IMAGE_BASE64: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9+/]+={0,2}$"));

/// `IMAGE_UPLOAD_NAME`.
pub(crate) fn is_image_name(value: &str) -> bool {
    IMAGE_NAME.is_match(value)
}

/// `IMAGE_UPLOAD_BASE64`.
pub(crate) fn is_image_base64(value: &str) -> bool {
    IMAGE_BASE64.is_match(value)
}

/// `imageUploadScript`: the image rides in a quoted here-document; the last line is `OK <path>`.
pub(crate) fn image_upload_script(data_base64: &str) -> String {
    [
        "set -u",
        r#"dir="$HOME/.board-images""#,
        r#"mkdir -p "$dir" || { echo "Khong tao duoc thu muc anh"; exit 1; }"#,
        r#"find "$dir" -maxdepth 1 -type f -name '??????????????-????????.*' -mtime +7 -delete 2>/dev/null"#,
        r#"file="$dir/$1""#,
        r#"base64 -d > "$file" <<'BOARD_IMAGE_B64' || { rm -f "$file"; echo "Khong ghi duoc anh"; exit 1; }"#,
        data_base64,
        "BOARD_IMAGE_B64",
        r#"[ -s "$file" ] || { echo "Khong ghi duoc anh"; exit 1; }"#,
        r#"echo "OK $file""#,
        "",
    ]
    .join("\n")
}

static COOLDOWN_UNTIL: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"machine_cooldown(?-u:\b)[^\n]*?(?-u:\b)until[{WS}]+([0-9]{{4}}-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9](?:\.[0-9]+)?Z)"
    ))
});

/// `cooldownUntil` and `cooldownReason`: the reader's message for a machine `InstaBox` rests,
/// in the board's local time; `None` when `output` is no cooldown refusal.
pub(crate) fn cooldown_reason(machine: &str, output: &str) -> Option<String> {
    let at = COOLDOWN_UNTIL.captures(output)?.get(1)?.as_str();
    let until = chrono::DateTime::parse_from_rfc3339(at).ok()?;
    let time = until.with_timezone(&chrono::Local).format("%H:%M");
    Some(format!(
        "Máy {machine} đang bị InstaBox cho nghỉ tới {time} (gói miễn phí chạy liền tối đa 8 tiếng). Agent trên máy không mất gì; mở lại sau giờ đó."
    ))
}

fn boxes(json: &str) -> Vec<Value> {
    match serde_json::from_str::<Value>(json) {
        Ok(Value::Array(items)) => items,
        _ => Vec::new(),
    }
}

/// `machineNames`: the names of `instabox ls --json`.
pub(crate) fn machine_names(json: &str) -> Vec<String> {
    boxes(json)
        .iter()
        .filter_map(|entry| entry.get("name")?.as_str().map(str::to_owned))
        .collect()
}

/// `listedMachines`: only a `running` machine is awake.
pub(crate) fn listed_machines(json: &str) -> Vec<(String, bool)> {
    boxes(json)
        .iter()
        .filter_map(|entry| {
            let name = entry.get("name")?.as_str()?.to_owned();
            Some((
                name,
                entry.get("state").and_then(Value::as_str) == Some("running"),
            ))
        })
        .collect()
}

/// `parseTmuxPanes`: the first pane per session, as the hub reports tmux sessions.
pub(crate) fn parse_tmux_panes(dump: &str, now_seconds: f64) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    let mut sessions = Vec::new();
    for line in dump.split('\n') {
        let parts: Vec<&str> = trim_js(line).split('|').collect();
        let (Some(name), Some(activity)) = (parts.first(), parts.get(2)) else {
            continue;
        };
        if !is_session(name) || !seen.insert((*name).to_owned()) {
            continue;
        }
        let last = number(activity);
        let idle = if last.is_finite() {
            round(now_seconds - last).max(0.0)
        } else {
            0.0
        };
        let mut session = json!({
            "name": name,
            "attached": parts.get(1).is_some_and(|value| number(value) > 0.0),
            "idle_seconds": super::snapshot::js_num(idle),
        });
        let cwd = parts.get(3..).map_or_default(|rest| rest.join("|"));
        if !cwd.is_empty() {
            session["cwd"] = Value::from(cwd);
        }
        sessions.push(session);
    }
    sessions
}

static MENU_OPTION: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"^[{WS}]*(?:[❯>][{WS}]*)?1\.[{WS}]+[^{WS}]")));
static MENU_FOOTER: LazyLock<Regex> =
    LazyLock::new(|| re("Esc to cancel|Enter to select|to navigate"));
static ANY_OPTION: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"^[{WS}]*(?:[❯>][{WS}]*)?[0-9]+\.[{WS}]+[^{WS}]")));
static BOX_DRAWING: LazyLock<Regex> = LazyLock::new(|| re("[│┃╭╮╰╯─━┌┐└┘]"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| re(&format!("[{WS}]+")));
static BULLET: LazyLock<Regex> = LazyLock::new(|| re(&format!("^[●⏺][{WS}]*")));
static OPTION_MARK: LazyLock<Regex> = LazyLock::new(|| re(&format!("^[❯>][{WS}]*")));
const QUESTION_MAX_CHARS: usize = 300;

fn tidy(line: &str) -> String {
    let unboxed = BOX_DRAWING.replace_all(line, " ");
    trim_js(&SPACES.replace_all(&unboxed, " ")).to_owned()
}

/// `askedQuestion`: what the Claude Code menu at the bottom of the screen asks, as one line.
pub(crate) fn asked_question(screen: &str) -> Option<String> {
    let trimmed = screen.trim_end_matches(crate::library::jsre::is_js_space);
    let lines: Vec<&str> = trimmed.split('\n').collect();
    let bottom = &lines[lines.len().saturating_sub(PEEK_TAIL_LINES)..];
    let first = bottom.iter().position(|line| MENU_OPTION.is_match(line))?;
    if !bottom.iter().any(|line| MENU_FOOTER.is_match(line)) {
        return None;
    }
    let head = bottom[..first]
        .iter()
        .map(|line| tidy(line))
        .rfind(|line| !line.is_empty());
    let options: Vec<String> = bottom[first..]
        .iter()
        .filter(|line| ANY_OPTION.is_match(line))
        .map(|line| OPTION_MARK.replace(&tidy(line), "").into_owned())
        .collect();
    let option_line = options.join(" / ");
    let text = match head {
        Some(head) => format!("{} — {option_line}", BULLET.replace(&head, "")),
        None => option_line,
    };
    Some(slice_utf16(&text, QUESTION_MAX_CHARS).to_owned())
}

fn sections(dump: &str, marker: &str) -> Vec<(String, Vec<String>)> {
    let prefix = format!("{marker} ");
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in dump.split('\n') {
        if let Some(name) = line.strip_prefix(&prefix) {
            out.push((trim_js(name).to_owned(), Vec::new()));
        } else if let Some((_, lines)) = out.last_mut() {
            lines.push(line.to_owned());
        }
    }
    out
}

/// `parsePanePeek`: the sessions whose screen asks the user something.
pub(crate) fn parse_pane_peek(dump: &str) -> BTreeMap<String, String> {
    let mut asking = BTreeMap::new();
    for (session, screen) in sections(dump, PEEK_MARKER) {
        if let Some(question) = asked_question(&screen.join("\n")) {
            asking.insert(session, question);
        }
    }
    asking
}

/// `parsePanePrompts`: the newest prompts per session, newest first.
pub(crate) fn parse_pane_prompts(dump: &str) -> BTreeMap<String, Vec<String>> {
    let mut by_session: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (session, lines) in sections(dump, PANE_PROMPTS_MARKER) {
        for line in lines {
            let Some(json) = line.strip_prefix("P ") else {
                continue;
            };
            let Ok(Value::String(text)) = serde_json::from_str::<Value>(json) else {
                continue;
            };
            if trim_js(&text).is_empty() {
                continue;
            }
            let list = by_session.entry(session.clone()).or_default();
            if list.len() < PROMPT_COUNT {
                list.push(slice_utf16(&text, PROMPT_MAX_CHARS).to_owned());
            }
        }
    }
    by_session
}

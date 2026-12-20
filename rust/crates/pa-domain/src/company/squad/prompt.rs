//! Port of `buildLeaderPrompt` of `squadModel.ts`: the rules, the reply shape, the team and the run
//! so far, in the exact words Node writes (English for a regular run, Vietnamese for a compact one).

use pa_protocol::messages::{OmpAgentInfo, SquadEvent, SquadEventKind};
use serde::Deserialize;

use super::completeness::SQUAD_DEFAULT_AGENT;
use super::model::{
    MemberKind, SQUAD_CONTEXT_EVENTS_MAX, SQUAD_CONTEXT_MEMBER_MAX_CHARS,
    SQUAD_CONTEXT_TEXT_MAX_CHARS, SQUAD_MAX_ROWS, SQUAD_MAX_TURNS, SquadMember, SquadReview,
    SquadReviewOutcome, is_open_item_status,
};
use crate::company::work_items::graph::priority_label;
use crate::company::work_items::js::clip;

/// One item of the run as the leader reads it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaderItemView {
    /// The item's #n: how the leader waits for it.
    pub sequence: i64,
    /// What the row or item asks for.
    pub text: String,
    /// Its status as reported.
    pub status: String,
    /// The assignee's ref, as the leader wrote it.
    pub assignee: String,
    /// P0 (most urgent) to P3.
    pub priority: i64,
    /// Its "done when" line, when it has one.
    #[serde(default)]
    pub acceptance: Option<String>,
    /// The #n of the items this one waits for.
    pub depends_on: Vec<i64>,
    /// The result, when there is one.
    #[serde(default)]
    pub result: Option<String>,
}

/// Everything one leader turn reads.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaderPromptInput {
    /// The folder's name.
    pub folder_name: String,
    /// The request text.
    pub request: String,
    /// The folder's repo paths.
    pub repos: Vec<String>,
    /// The omp agents a row may name.
    pub agents: Vec<OmpAgentInfo>,
    /// Whether a judge agent decides finished items, rather than the leader.
    pub auto_judge: bool,
    /// Compact behavior is fixed for the lifetime of the run.
    #[serde(default)]
    pub compact: bool,
    /// The team.
    pub members: Vec<SquadMember>,
    /// The work items of the folder.
    pub items: Vec<LeaderItemView>,
    /// Finished items not read yet.
    pub reviews: Vec<SquadReview>,
    /// The run's events, oldest first.
    pub history: Vec<SquadEvent>,
    /// This turn, from 1.
    pub turn: i64,
    /// Turns the run may spend; `None` means the cap.
    #[serde(default)]
    pub max_turns: Option<i64>,
}

const NEW_SESSION_REF: &str = "new-session";
const CLAUDE_REF: &str = "claude";

/// The prompt one leader turn reads.
#[must_use]
pub fn build_leader_prompt(input: &LeaderPromptInput) -> String {
    let compact = input.compact;
    let pick = |vi: &str, en: &str| {
        if compact {
            vi.to_owned()
        } else {
            en.to_owned()
        }
    };
    let mut lines = rule_lines(input);
    lines.extend(pipeline_lines(input));
    lines.extend([
        String::new(),
        pick("Chỉ trả lời đúng một đối tượng JSON, không thêm lời dẫn hay khung mã.", "Reply with ONLY one JSON object: no text before or after it, no code fence."),
        pick(
            "{\"assignments\":[{\"assignee\":\"<new-session hoặc claude>\",\"agent\":\"task\",\"repo\":\"<đường dẫn repo>\",\"role\":\"worker\",\"areas\":[\"web:src/app\"],\"text\":\"<yêu cầu>\",\"reason\":\"<lý do>\",\"acceptance\":\"<điều kiện xong>\",\"priority\":2,\"dependsOn\":[]}],\"note\":\"<tóm tắt hoặc câu hỏi>\",\"done\":false}",
            "{\"assignments\":[{\"assignee\":\"auto\",\"agent\":\"task\",\"repo\":\"<repo path>\",\"role\":\"worker\",\"areas\":[\"web:src/app\"],\"text\":\"<prompt>\",\"reason\":\"<one short sentence>\",\"acceptance\":\"<done when>\",\"priority\":2,\"dependsOn\":[]}],\"note\":\"<one short sentence for the user>\",\"done\":false}",
        ),
        pick(
            "Chỉ đặt \"done\" thành true khi mọi việc đã hoàn thành. Note cuối phải có tóm tắt theo repo, nhánh/worktree, test và mã thoát, phần còn lại, mục \"Cần bạn quyết:\". Còn việc đang chạy và chưa cần giao thêm: \"assignments\": [], \"done\": false (board chờ các việc đó xong rồi hỏi lại bạn).",
            "Set \"done\" to true only when the request is complete, judged from the results below. Then \"assignments\" must be []. While items are still open and nothing new is needed, reply \"assignments\": [] with \"done\": false: the board waits for them and asks you again.",
        ),
        String::new(),
        pick("## Yêu cầu", "## Request"),
        input.request.clone(),
        String::new(),
        pick("## Repo", "## Repos"),
    ]);
    lines.extend(repo_lines(&input.repos));
    lines.extend([String::new(), pick("## Agent", "## Agents")]);
    lines.extend(agent_lines(&input.agents));
    lines.extend([String::new(), pick("## Thành viên đội", "## Team")]);
    lines.extend(team_lines(&input.members));
    lines.extend([
        String::new(),
        pick("## Việc của yêu cầu này", "## Work items of this request"),
    ]);
    lines.extend(item_lines(&input.items));
    lines.extend([
        String::new(),
        pick(
            "## Kết quả mới từ lượt trước",
            "## New results since your last turn",
        ),
    ]);
    lines.extend(review_lines(&input.reviews));
    lines.extend([
        String::new(),
        pick("## Các bước trước, gồm trả lời của bạn", "## Earlier steps"),
    ]);
    lines.extend(history_lines(&input.history));
    let max_turns = input.max_turns.unwrap_or(SQUAD_MAX_TURNS);
    lines.push(String::new());
    lines.push(if compact {
        format!("Đây là lượt {} trên {max_turns}.", input.turn)
    } else {
        format!("This is turn {} of {max_turns}.", input.turn)
    });
    lines.join("\n")
}

/// The opening line and the rules every reply follows.
fn rule_lines(input: &LeaderPromptInput) -> Vec<String> {
    let compact = input.compact;
    let pick = |vi: &str, en: &str| {
        if compact {
            vi.to_owned()
        } else {
            en.to_owned()
        }
    };
    vec![
        if compact {
            format!(
                "Bạn là trưởng đội của dự án \"{}\". Hãy phân việc tiếp theo cho các repo, hoặc kết luận đội đã hoàn thành yêu cầu.",
                input.folder_name
            )
        } else {
            format!(
                "You are the squad leader for the project folder \"{}\". The user gave the team the request below. Decide which team members should do which work next, or that the request is finished.",
                input.folder_name
            )
        },
        String::new(),
        pick("Nguyên tắc:", "Rules:"),
        pick(
            "- Bạn không tự chạy công cụ hay làm việc; mỗi assignment là một yêu cầu để người được giao thực hiện.",
            "- You run no tools and do no work yourself. Each assignment is a prompt its assignee will run.",
        ),
        pick(
            "- \"assignee\" chỉ là \"new-session\" (mở phiên omp mới) hoặc \"claude\" (một lượt Claude Code); không dùng phiên đang có hay \"auto\".",
            "- \"assignee\" is an id listed under \"Team\", \"auto\" (the scheduler picks a free agent in the row repo), or \"new-session\" (a fresh omp chat in the folder). Never invent an id. Omitted means \"auto\".",
        ),
        pick(
            "- Việc NẶNG (sửa nhiều file hoặc nhiều tầng, tính năng mới, refactor, lỗi khó tìm nguyên nhân, phải build/test lặp lại) chia đôi: cứ 2 việc nặng thì 1 giao \"claude\", 1 giao \"new-session\"; chỉ có 1 việc nặng thì giao \"claude\". Việc nhẹ (đọc, tra cứu, sửa nhỏ 1-2 file, kiểm thử, tóm tắt) luôn giao \"new-session\".",
            "- \"claude\" as an \"assignee\" is a Claude Code run.",
        ),
        pick(
            "- \"repo\" phải là một đường dẫn trong danh sách repo; bỏ trống nghĩa là thư mục gốc.",
            "- \"repo\" is one of the paths under \"Repos\": the repo the row works in. Omitted means the folder root.",
        ),
        if compact {
            "- \"agent\" phải là \"task\" cho mọi việc được giao.".to_owned()
        } else {
            format!(
                "- \"agent\" is one name under \"Agents\". Omitted means \"{SQUAD_DEFAULT_AGENT}\", the default worker. Read-only agents only report; \"{SQUAD_DEFAULT_AGENT}\" changes code."
            )
        },
        pick(
            "- \"role\" (advisor, worker, qa, judge hoặc chat) chọn phiên và model chạy việc: worker sửa code, qa kiểm thử, advisor đọc và đánh giá. Việc cùng repo và cùng role dùng lại một phiên.",
            "- \"role\" is one of: advisor, worker, qa, judge, chat. Omitted means no role.",
        ),
        pick(
            "- \"areas\" ghi các vùng code phù hợp, tối đa 8 mục.",
            "- \"areas\" lists the lowercase code areas a row edits, such as web:src/app; at most 8. Read-only agents take none.",
        ),
        pick(
            "- \"priority\" từ 0 (gấp nhất) đến 3; \"acceptance\" mô tả điều kiện hoàn thành; \"dependsOn\" ghi các việc phải xong trước.",
            "- Optional per assignment: \"priority\" from 0 (most urgent) to 3 (least), default 2; \"acceptance\", a short \"done when\" the result must meet; \"dependsOn\", the 0-based positions of OTHER assignments in this reply that must finish first, plus \"#n\" for open work items listed below. Leave out what you do not need.",
        ),
        pick(
            "- Mỗi assignment nêu một lý do ngắn.",
            "- Give each assignment a \"reason\" in one short sentence.",
        ),
        format!(
            "- {} {SQUAD_MAX_ROWS} {}",
            if compact {
                "Tối đa"
            } else {
                "Propose at most"
            },
            if compact {
                "việc mỗi lượt."
            } else {
                "assignments per reply."
            }
        ),
        pick(
            "- Viết mọi nội dung bằng tiếng Việt.",
            "- Write \"text\", \"reason\", \"acceptance\" and \"note\" in Vietnamese.",
        ),
    ]
}

/// The compact rules, or the regular work pipeline and judging line.
fn pipeline_lines(input: &LeaderPromptInput) -> Vec<String> {
    if input.compact {
        let mut lines: Vec<String> = [
            "Chế độ gọn:",
            "- Chia việc theo repo. Một repo có thể nhận nhiều việc trong một lượt khi các việc đụng vùng code khác nhau (areas không trùng); board chạy song song có giới hạn theo repo. Assignee theo quy tắc ở trên (\"new-session\" hoặc \"claude\"), agent \"task\".",
            "- Mỗi việc phải tự trọn gói: tự khảo sát repo, thực hiện, chạy test phù hợp, tự review thay đổi, rồi báo bằng chứng file:dòng, lệnh đã chạy và mã thoát.",
            "- Dùng dependsOn khi một repo cần repo khác hoàn tất trước (ví dụ Backend trước Web).",
            "- Khi có kết quả: nếu thiếu, lỗi hoặc agent dừng hỏi thì giao MỘT việc bổ sung cho đúng repo; tự trả lời câu hỏi nếu suy ra được từ yêu cầu, nếu không thì đưa vào câu hỏi cuối.",
            "- Không giao việc không đảo ngược như gộp main, deploy, xoá dữ liệu hoặc xử lý secret; đưa việc đó vào câu hỏi cuối.",
            "- Khi done, note là tổng kết cho người dùng: từng repo đã làm gì, nhánh/worktree, test; phần còn lại; mục \"Cần bạn quyết:\" với danh sách đánh số hoặc \"Không có\".",
        ]
        .map(str::to_owned)
        .to_vec();
        let answered = input.history.iter().any(|event| {
            event
                .message
                .as_deref()
                .is_some_and(|message| message.starts_with("Trả lời của bạn:"))
        });
        if answered {
            lines.push("- Đã có câu trả lời của người dùng ở lịch sử; phải tính đến câu trả lời đó trong lượt này.".to_owned());
        }
        return lines;
    }
    vec![
        "Work pipeline for each request:".to_owned(),
        "1. If facts are missing (where the code lives, how it works, what is required), first assign a read-only \"scout\" row that reports them.".to_owned(),
        format!("2. Code changes go to \"{SQUAD_DEFAULT_AGENT}\" rows with a repo and areas."),
        "3. Each row that changes code is followed by a \"reviewer\" row that depends on it. Skip the reviewer only for trivial mechanical work done by \"sonic\".".to_owned(),
        "4. Add a \"security-reviewer\" row that depends on any row that touches auth, user input, SQL, tokens, file paths, or shell commands.".to_owned(),
        "5. Every row has an \"acceptance\" line that says what done means.".to_owned(),
        String::new(),
        if input.auto_judge {
            "Judging: automatic judging is on. A judge agent decides each finished item; you read only the judged results.".to_owned()
        } else {
            "Judging: automatic judging is off. You judge each finished result against its \"done when\" line.".to_owned()
        },
    ]
}

fn team_lines(members: &[SquadMember]) -> Vec<String> {
    let mut lines: Vec<String> = members
        .iter()
        .map(|member| {
            let mut parts = vec![
                format!("- {}", member.reference),
                if member.kind == MemberKind::Herdr {
                    "herdr pane"
                } else {
                    "omp session"
                }
                .to_owned(),
                format!(
                    "\"{}\"",
                    clip(&member.label, SQUAD_CONTEXT_MEMBER_MAX_CHARS)
                ),
                format!("status {}", member.status),
            ];
            let set = |value: &Option<String>| {
                value
                    .as_deref()
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned)
            };
            if let Some(repo) = set(&member.repo) {
                parts.push(format!(
                    "repo {}",
                    clip(&repo, SQUAD_CONTEXT_MEMBER_MAX_CHARS)
                ));
            }
            if let Some(branch) = set(&member.branch) {
                parts.push(format!(
                    "branch {}",
                    clip(&branch, SQUAD_CONTEXT_MEMBER_MAX_CHARS)
                ));
            }
            if let Some(cwd) = set(&member.cwd) {
                parts.push(format!("cwd {cwd}"));
            }
            if let Some(title) = set(&member.title) {
                parts.push(format!(
                    "title \"{}\"",
                    clip(&title, SQUAD_CONTEXT_MEMBER_MAX_CHARS)
                ));
            }
            parts.push(if member.role.is_empty() {
                "role: none".to_owned()
            } else {
                format!("role: \"{}\"", member.role)
            });
            parts.push(format!("queued items: {}", member.queued));
            let current = member
                .current_item
                .map_or_else(|| "none".to_owned(), |n| format!("#{n}"));
            parts.push(format!("current item: {current}"));
            parts.join(" · ")
        })
        .collect();
    lines.push("- auto · the scheduler picks a free agent in the row repo".to_owned());
    lines.push(format!(
        "- {NEW_SESSION_REF} · opens a new omp chat in the folder when assigned"
    ));
    lines.push(format!("- {CLAUDE_REF} · a Claude Code run"));
    lines
}

fn repo_lines(repos: &[String]) -> Vec<String> {
    if repos.is_empty() {
        return vec!["(no repos: leave \"repo\" out)".to_owned()];
    }
    repos.iter().map(|repo| format!("- {repo}")).collect()
}

fn agent_lines(agents: &[OmpAgentInfo]) -> Vec<String> {
    if agents.is_empty() {
        return vec!["(no agents: leave \"agent\" out)".to_owned()];
    }
    agents
        .iter()
        .map(|agent| {
            let kind = if agent.read_only {
                "read-only"
            } else {
                "changes code"
            };
            let note = clip(&agent.description, SQUAD_CONTEXT_MEMBER_MAX_CHARS);
            format!("- {} · {kind} · {note}", agent.name)
        })
        .collect()
}

fn item_lines(items: &[LeaderItemView]) -> Vec<String> {
    if items.is_empty() {
        return vec!["(none yet)".to_owned()];
    }
    let mut lines = Vec::new();
    for item in items {
        lines.push(format!(
            "- #{} [{}] {} · assigned to {}",
            item.sequence,
            item.status,
            clip(&item.text, SQUAD_CONTEXT_TEXT_MAX_CHARS),
            item.assignee
        ));
        if is_open_item_status(&item.status) {
            lines.push(format!("  priority {}", priority_label(item.priority)));
            if let Some(acceptance) = &item.acceptance {
                lines.push(format!("  done when: {acceptance}"));
            }
            if !item.depends_on.is_empty() {
                let waits: Vec<String> = item.depends_on.iter().map(|n| format!("#{n}")).collect();
                lines.push(format!("  waits for: {}", waits.join(", ")));
            }
        }
        if let Some(result) = &item.result {
            lines.push(format!("  result: {result}"));
        }
    }
    lines
}

fn review_lines(reviews: &[SquadReview]) -> Vec<String> {
    if reviews.is_empty() {
        return vec!["(none)".to_owned()];
    }
    let mut lines = Vec::new();
    for review in reviews {
        let label = match review.outcome {
            SquadReviewOutcome::Review => "waiting for judgment",
            SquadReviewOutcome::Done => "done",
            SquadReviewOutcome::Failed => "failed",
        };
        lines.push(format!(
            "- [{label}] {}",
            clip(&review.text, SQUAD_CONTEXT_TEXT_MAX_CHARS)
        ));
        if let Some(acceptance) = &review.acceptance {
            lines.push(format!("  done when: {acceptance}"));
        }
        if let Some(result) = &review.result {
            lines.push(format!("  result: {result}"));
        }
        if let Some(conflicts) = &review.conflicts {
            lines.push(format!("  conflicts: {conflicts}"));
        }
    }
    lines
}

fn history_lines(history: &[SquadEvent]) -> Vec<String> {
    let recent = &history[history.len().saturating_sub(SQUAD_CONTEXT_EVENTS_MAX)..];
    if recent.is_empty() {
        return vec!["(none)".to_owned()];
    }
    recent
        .iter()
        .map(|event| {
            let kind = event_kind_name(event.kind);
            match &event.message {
                Some(message) => format!("- {kind}: {message}"),
                None => format!("- {kind}"),
            }
        })
        .collect()
}

/// The wire name of an event kind.
#[must_use]
pub fn event_kind_name(kind: SquadEventKind) -> &'static str {
    match kind {
        SquadEventKind::Request => "request",
        SquadEventKind::Turn => "turn",
        SquadEventKind::Proposal => "proposal",
        SquadEventKind::Approved => "approved",
        SquadEventKind::Review => "review",
        SquadEventKind::Done => "done",
        SquadEventKind::Dismissed => "dismissed",
        SquadEventKind::Failed => "failed",
        SquadEventKind::Stopped => "stopped",
    }
}

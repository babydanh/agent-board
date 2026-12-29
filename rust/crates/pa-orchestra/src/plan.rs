//! The `plan` block a conductor prints before it splits work.

use serde_json::Value;

const OPEN: &str = "```plan";
const CLOSE: &str = "```";
/// Entries of one plan that are kept.
const MAX_ENTRIES: usize = 20;
/// Files of one entry that are kept, and their length.
const MAX_FILES: usize = 50;
const MAX_FILE: usize = 200;
/// Characters of one entry's instructions: far more than a task takes, since the rest would be lost.
const MAX_TASK: usize = 20_000;
/// Characters of why a part stays here: it is one short line on a card.
const MAX_WHY: usize = 60;
/// Characters of a part's command.
pub(crate) const MAX_CHECK: usize = 1_000;
/// Characters of the goal: a few lines above the parts.
const MAX_GOAL: usize = 600;

/// One planned part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The id the block uses.
    pub id: String,
    /// The part's short name.
    pub title: String,
    /// The app of a workspace it works on.
    pub app: String,
    /// Whom it is for, below this conductor.
    pub to: String,
    /// Ids of the earlier entries it follows.
    pub after: Vec<String>,
    /// Files it says it will change.
    pub files: Vec<String>,
    /// It says it takes long.
    pub heavy: bool,
    /// It needs this computer.
    pub home: bool,
    /// What a worker elsewhere is told to do.
    pub task: String,
    /// Why it needs this computer; empty for one that does not.
    pub why: String,
    /// When it counts as done, and the one command that proves it.
    pub done: String,
    pub check: String,
    /// `add` or `urgent` for work that belongs into what its worker is doing now.
    pub join: String,
    /// The app's ids of the parts it is given instead of.
    pub replaces: Vec<String>,
}

/// Splits `text` into what the user reads and the plan. A block without a JSON list of parts plans
/// nothing; it is hidden all the same.
pub fn take(text: &str) -> (String, Vec<Entry>) {
    let Some((before, rest)) = text.split_once(OPEN) else {
        return (text.to_owned(), Vec::new());
    };
    // No end: the words were cut off inside the block.
    let (block, after) = rest.split_once(CLOSE).unwrap_or((rest, ""));
    let (before, after) = (before.trim(), after.trim());
    let gap = if before.is_empty() || after.is_empty() {
        ""
    } else {
        "\n\n"
    };
    (format!("{before}{gap}{after}"), entries(block))
}

/// Whether `text` holds a plan's block, readable or not.
pub fn has_block(text: &str) -> bool {
    text.contains(OPEN)
}

/// The goal the block of `text` says beside its parts; empty when it is a bare list.
pub fn goal(text: &str) -> String {
    let block = text.split_once(OPEN).map(|(_, rest)| rest);
    let block = block.and_then(|rest| rest.split(CLOSE).next());
    let said = block.and_then(|block| serde_json::from_str::<Value>(block).ok());
    let said = said.as_ref().and_then(|said| said["goal"].as_str());
    let lines = said.unwrap_or_default().lines().map(str::trim);
    let lines: Vec<&str> = lines.filter(|line| !line.is_empty()).collect();
    lines.join("\n").chars().take(MAX_GOAL).collect()
}

fn entries(block: &str) -> Vec<Entry> {
    let items = match serde_json::from_str::<Value>(block) {
        Ok(Value::Array(items)) => items,
        Ok(Value::Object(mut said)) => match said.remove("parts") {
            Some(Value::Array(items)) => items,
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let mut plan: Vec<Entry> = Vec::new();
    for item in items.iter().take(MAX_ENTRIES) {
        let title = item["title"].as_str().unwrap_or("").trim();
        let id = name(&item["id"]);
        if title.is_empty() || plan.iter().any(|entry| entry.id == id) {
            continue;
        }
        // Only earlier entries: an edge can then never close a circle.
        let after = item["after"].as_array().into_iter().flatten().map(name);
        let after = after
            .filter(|id| plan.iter().any(|entry| entry.id == *id))
            .collect();
        plan.push(Entry {
            id,
            title: title.to_owned(),
            app: item["app"].as_str().unwrap_or("").trim().to_owned(),
            to: item["to"].as_str().unwrap_or("").trim().to_owned(),
            after,
            files: files(&item["files"]),
            heavy: item["heavy"] == true,
            home: item["home"] == true,
            task: item["task"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(MAX_TASK)
                .collect(),
            why: why(item),
            done: criterion(&item["done"]),
            check: check(&item["check"]),
            join: ["urgent", "add"]
                .into_iter()
                .find(|flag| item[*flag] == true)
                .unwrap_or_default()
                .to_owned(),
            replaces: item["replaces"]
                .as_array()
                .into_iter()
                .flatten()
                .map(name)
                .collect(),
        });
    }
    plan
}

/// When a part is done: every line of it, as one.
fn criterion(value: &Value) -> String {
    let said: Vec<&str> = value.as_str().unwrap_or("").split_whitespace().collect();
    said.join(" ").chars().take(MAX_TASK).collect()
}

/// The one command of a part. Cut short it would fail or prove something else: one that is too long,
/// or of several lines, counts as missing, and the plan is asked for again.
fn check(value: &Value) -> String {
    let said = value.as_str().unwrap_or("").trim();
    let whole = said.lines().count() <= 1 && said.chars().count() <= MAX_CHECK;
    if whole { said } else { "" }.to_owned()
}

/// One line, and only of a part that stays here.
fn why(item: &Value) -> String {
    let said = item["why"].as_str().filter(|_| item["home"] == true);
    let words: Vec<&str> = said.unwrap_or("").split_whitespace().collect();
    words.join(" ").chars().take(MAX_WHY).collect()
}

fn files(list: &Value) -> Vec<String> {
    let names = list.as_array().into_iter().flatten();
    let names = names
        .filter_map(Value::as_str)
        .filter(|name| name.len() <= MAX_FILE);
    names.take(MAX_FILES).map(str::to_owned).collect()
}

fn name(id: &Value) -> String {
    id.as_str().map_or_else(|| id.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.title.as_str()).collect()
    }

    #[test]
    fn the_block_is_hidden_and_read() {
        let (shown, plan) = take(
            "Mình chia 2 phần.\n\n```plan\n[{\"id\":\"1\",\"title\":\"Sửa\",\"after\":[]},{\"id\":\"2\",\"title\":\"Soát\",\"after\":[\"1\"]}]\n```\nBắt đầu.",
        );
        assert_eq!(shown, "Mình chia 2 phần.\n\nBắt đầu.");
        assert_eq!(titles(&plan), ["Sửa", "Soát"]);
        assert_eq!(plan[1].after, ["1"]);
    }

    #[test]
    fn a_criterion_of_several_lines_keeps_them_all() {
        let (_, plan) = take(
            "```plan\n[{\"id\":\"1\",\"title\":\"A\",\"done\":\"lưu được\\nmở lại còn\"}]\n```",
        );
        assert_eq!(plan[0].done, "lưu được mở lại còn");
    }

    #[test]
    fn a_check_is_whole_or_none_since_a_cut_one_proves_nothing() {
        let of = |check: &str| {
            let block = serde_json::json!([{ "id": "1", "title": "A", "check": check }]);
            take(&format!("```plan\n{block}\n```")).1[0].check.clone()
        };
        let long = format!("bash -c '{}'", "x".repeat(500));
        assert_eq!(of(&long), long);
        assert_eq!(of(&"x".repeat(1_001)), "");
        assert_eq!(of("set -e\npnpm test"), "");
        assert_eq!(of(" pnpm test \n"), "pnpm test");
    }

    #[test]
    fn bad_json_is_hidden_and_ignored() {
        let (shown, plan) = take("A\n```plan\n[{oops\n```\n");
        assert_eq!((shown.as_str(), plan.len()), ("A", 0));
    }

    #[test]
    fn a_block_cut_off_is_hidden_to_the_end() {
        assert_eq!(take("A\n```plan\n[{\"id\"").0, "A");
    }

    #[test]
    fn edges_that_make_a_cycle_or_name_nothing_are_dropped() {
        let (_, plan) = take(
            "```plan\n[{\"id\":\"1\",\"title\":\"A\",\"after\":[\"2\",\"1\",\"9\"]},{\"id\":\"2\",\"title\":\"B\",\"after\":[\"1\"]}]\n```",
        );
        assert_eq!(plan[0].after, Vec::<String>::new());
        assert_eq!(plan[1].after, ["1"]);
    }

    #[test]
    fn numbers_as_ids_and_entries_without_a_title_are_tolerated() {
        let (_, plan) = take(
            "```plan\n[{\"id\":1,\"title\":\"A\"},{\"id\":2},{\"id\":3,\"title\":\"C\",\"after\":[1]}]\n```",
        );
        assert_eq!(titles(&plan), ["A", "C"]);
        assert_eq!(plan[1].after, ["1"]);
    }

    #[test]
    fn why_a_part_stays_here_is_kept_short_and_only_for_one_that_does() {
        let long = "x".repeat(200);
        let (_, plan) = take(&format!(
            "```plan\n[{{\"id\":1,\"title\":\"A\",\"home\":true,\"why\":\" cần khoá\\nVNPay \"}},\
             {{\"id\":2,\"title\":\"B\",\"why\":\"thừa\"}},{{\"id\":3,\"title\":\"C\",\"home\":true,\"why\":\"{long}\"}}]\n```"
        ));
        assert_eq!(plan[0].why, "cần khoá VNPay");
        assert_eq!(plan[1].why, "");
        assert_eq!(plan[2].why.chars().count(), 60);
    }

    #[test]
    fn a_block_may_say_the_goal_beside_its_parts() {
        let text = "Mình chia.\n```plan\n{\"goal\":\" Lưu đội hình không mất người \\n\\n Giữ nguyên API \",\"parts\":[{\"id\":\"1\",\"title\":\"Sửa\"}]}\n```";
        let (shown, plan) = take(text);
        assert_eq!((shown.as_str(), titles(&plan)), ("Mình chia.", vec!["Sửa"]));
        assert_eq!(goal(text), "Lưu đội hình không mất người\nGiữ nguyên API");
    }

    #[test]
    fn a_goal_is_kept_short_and_a_bare_list_has_none() {
        let long = "x".repeat(2_000);
        let text = format!("```plan\n{{\"goal\":\"{long}\",\"parts\":[]}}\n```");
        assert_eq!(goal(&text).chars().count(), MAX_GOAL);
        assert_eq!(goal("```plan\n[{\"id\":\"1\",\"title\":\"A\"}]\n```"), "");
    }

    #[test]
    fn other_fences_stay() {
        let text = "```js\nplan()\n```";
        assert_eq!(take(text), (text.to_owned(), vec![]));
    }
}

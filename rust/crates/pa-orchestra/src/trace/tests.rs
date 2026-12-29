use super::*;
use crate::contract::Page;
use crate::contract::trace::Line;
use read::{After, Wanted};

struct Lab {
    root: PathBuf,
}

impl Lab {
    fn new() -> Self {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-trace-{id}"));
        Self { root }
    }

    /// Written as by one run of the app.
    fn write(&self, owner: &str, all: impl IntoIterator<Item = Ran>) {
        let mut last = HashMap::new();
        for ran in all {
            assert!(add(&self.root, owner, ran, &mut last));
        }
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap()
    }

    fn output(&self, owner: &str, key: &str) -> Option<String> {
        read::output(&self.root, owner, key).map(|found| found.output)
    }

    fn page(&self, owners: &[&str], after: Option<&str>, words: &str, failed: bool) -> Page<Line> {
        let wanted = Wanted {
            owners: owners
                .iter()
                .map(|id| ((*id).to_owned(), id.to_uppercase()))
                .collect(),
            words: words.split_whitespace().map(str::to_owned).collect(),
            failed,
            after: after.map(|after| After::parse(after).unwrap()),
        };
        read::list(&self.root, wanted)
    }

    /// Every page to the end, as "owner what".
    fn whole(&self, owners: &[&str], words: &str) -> Vec<String> {
        let (mut all, mut after) = (Vec::new(), None);
        loop {
            let page = self.page(owners, after.as_deref(), words, false);
            let shown = page.items.iter();
            all.extend(shown.map(|line| format!("{} {}", line.owner, line.what)));
            after = page.next;
            if after.is_none() {
                return all;
            }
        }
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn ran(at: i64, what: &str, output: &str) -> Ran {
    Ran {
        key: format!("{at}-1"),
        at,
        tool: "Bash".to_owned(),
        what: what.to_owned(),
        output: output.to_owned(),
        ..Ran::default()
    }
}

/// Built here so that no scanner takes it for a real one.
fn secret() -> String {
    format!("ghp_{}", "a1B2".repeat(9))
}

#[test]
fn a_long_output_keeps_its_head_and_tail_and_says_what_is_missing() {
    let lab = Lab::new();
    let long = format!("đầu{}cuối", "é".repeat(100_000));
    lab.write("o1", [ran(5, "x", &long)]);
    let kept = read::output(&lab.root, "o1", "5-1").unwrap();
    let left = kept.cut.unwrap();
    assert!(kept.output.len() <= MAX_OUTPUT);
    assert!(kept.output.starts_with("đầué") && kept.output.ends_with("écuối"));
    assert!(
        kept.output
            .contains(&format!("\n… bỏ {} KB …\n", left / 1024))
    );
    let shown = kept.output.chars().filter(|c| *c == 'é').count() as u64;
    assert_eq!(shown * 2 + left, 200_000, "every byte is shown or counted");
}

#[test]
fn a_secret_is_hidden_before_the_cut_goes_through_it() {
    let half = (MAX_OUTPUT - MARK) / 2;
    for back in [1, 10, 20, 38] {
        let text = format!(
            "{}{}{}",
            ".".repeat(half - back),
            secret(),
            ".".repeat(half * 2)
        );
        let line = serde_json::to_string(&record_of(ran(1, "x", &text))).unwrap();
        assert!(!line.contains("ghp_a"), "{back}");
    }
}

#[test]
fn command_and_output_are_masked_and_the_command_stays_readable() {
    let output = format!(
        "\u{1b}[31mtoken=\u{1b}[0m{}\r\nDATABASE=x\nok\u{7}",
        secret()
    );
    let command = format!(
        "RUST_LOG=\"a b\" API_KEY=abc123 cargo test --token {}",
        secret()
    );
    let kept = record_of(ran(1, &command, &output));
    assert_eq!(
        kept.what,
        "RUST_LOG=[đã che] API_KEY=[đã che] cargo test --token [đã che]"
    );
    assert_eq!(kept.output, "token=[đã che]\nDATABASE=[đã che]\nok");
    assert_eq!((kept.lines, kept.cut), (3, None));
}

#[test]
fn an_output_with_a_file_of_its_own_is_kept_from_there() {
    const ENDS: usize = "đầucuối".len();
    let lab = Lab::new();
    fs::create_dir_all(&lab.root).unwrap();
    let file = lab.root.join("out.txt");
    fs::write(&file, format!("đầu\n{}\ncuối", "x".repeat(40_000))).unwrap();
    let told = |file: PathBuf| Ran {
        file: Some(file),
        ..ran(1, "x", "phần đầu")
    };
    let kept = record_of(told(file.clone()));
    assert!(kept.output.ends_with("\ncuối") && kept.cut.is_none());
    // Too long to read whole: its ends, and all that is missing counted.
    let long = MAX_OWN_FILE + 1000;
    fs::write(
        &file,
        format!(
            "đầu{}cuối",
            "x".repeat(usize::try_from(long).unwrap() - ENDS)
        ),
    )
    .unwrap();
    let size = fs::metadata(&file).unwrap().len();
    let kept = record_of(told(file));
    assert!(kept.output.starts_with("đầu") && kept.output.ends_with("cuối"));
    let shown = kept.output.chars().filter(|c| *c == 'x').count() as u64;
    assert_eq!(shown + ENDS as u64 + kept.cut.unwrap(), size);
    assert_eq!(record_of(told(lab.root.join("gone"))).output, "phần đầu");
}

#[test]
fn a_full_file_becomes_the_old_one_and_pages_go_on_into_it() {
    let lab = Lab::new();
    // Three files' worth, so that one is thrown away.
    let output = "y".repeat(MAX_OUTPUT - 100);
    let count = 3 * MAX_FILE / MAX_OUTPUT as u64;
    lab.write(
        "o1",
        (1..=i64::try_from(count).unwrap()).map(|n| ran(n * 10, &n.to_string(), &output)),
    );
    let size = |name: &str| fs::metadata(lab.root.join(name)).unwrap().len();
    assert!(size("o1.ndjson") <= MAX_FILE && size("o1.1.ndjson") <= MAX_FILE);
    assert_eq!(fs::read_dir(&lab.root).unwrap().count(), 2);
    let all = lab.whole(&["o1"], "");
    let expected: Vec<String> = (0..all.len() as u64)
        .map(|n| format!("o1 {}", count - n))
        .collect();
    assert_eq!(all, expected);
    assert!(all.len() as u64 > MAX_FILE / MAX_OUTPUT as u64);
    // The oldest there is, from the old file.
    let oldest = count + 1 - all.len() as u64;
    assert!(lab.output("o1", &format!("{}-1", oldest * 10)).is_some());
    assert!(lab.output("o1", "10-1").is_none(), "gone with its file");
}

#[test]
fn several_files_are_one_list_by_time_over_all_pages() {
    let lab = Lab::new();
    let owners = ["o1", "o10", "o2"];
    let mut expected = Vec::new();
    for (n, owner) in owners.iter().enumerate() {
        // Some at the very same moment in two files.
        let times: Vec<i64> = (0..400).map(|at| at * [2, 3, 5][n] + 1000).collect();
        lab.write(owner, times.iter().map(|at| ran(*at, &at.to_string(), "")));
        expected.extend(times.iter().map(|at| (*at, *owner)));
    }
    expected.sort_unstable();
    let expected: Vec<String> = expected
        .iter()
        .rev()
        .map(|(at, o)| format!("{o} {at}"))
        .collect();
    assert_eq!(lab.whole(&owners, ""), expected);
    let first = lab.page(&owners, None, "", false);
    assert_eq!((first.items.len(), first.items[0].who.as_str()), (50, "O2"));
    // What is written meanwhile does not move the next page.
    lab.write("o1", [ran(9000, "mới", "")]);
    let second = lab.page(&owners, first.next.as_deref(), "", false);
    assert_eq!(
        format!("{} {}", second.items[0].owner, second.items[0].what),
        expected[50]
    );
}

#[test]
fn words_are_looked_for_in_command_and_output_and_failed_ones_alone() {
    let lab = Lab::new();
    let failed = Ran {
        failed: true,
        exit: Some(2),
        ms: 7,
        ..ran(3, "cargo test", "Lỗi Ở ĐÂY")
    };
    lab.write(
        "o1",
        [
            ran(1, "cargo build", "xong"),
            ran(2, "ls", "Cargo.toml"),
            failed,
        ],
    );
    assert_eq!(
        lab.whole(&["o1"], "cargo"),
        ["o1 cargo test", "o1 ls", "o1 cargo build"]
    );
    assert_eq!(lab.whole(&["o1"], "cargo đây"), ["o1 cargo test"]);
    let page = lab.page(&["o1"], None, "", true);
    assert_eq!(page.items.len(), 1);
    let line = &page.items[0];
    assert_eq!((line.exit, line.ms, line.lines), (Some(2), Some(7), 1));
    assert_eq!((line.id.as_str(), line.at), ("o1:3-1", 3));
}

/// Nothing found in what one request may read: the page is empty and the next one goes on.
#[test]
fn a_search_that_finds_nothing_reads_a_piece_at_a_time() {
    let lab = Lab::new();
    let output = "y".repeat(MAX_OUTPUT - 100);
    let first = ran(1, "cái kim", "");
    lab.write(
        "o1",
        std::iter::once(first).chain((2..300).map(|n| ran(n, "x", &output))),
    );
    let page = lab.page(&["o1"], None, "kim", false);
    assert!(page.items.is_empty() && page.next.is_some());
    assert_eq!(lab.whole(&["o1"], "kim"), ["o1 cái kim"]);
}

#[test]
fn a_broken_line_is_passed_over_and_the_next_one_is_whole() {
    let lab = Lab::new();
    lab.write("o1", [ran(1, "một", ""), ran(2, "hai", "")]);
    // Cut off in the middle of a line, as by a loss of power.
    open(&lab.root.join("o1.ndjson"))
        .unwrap()
        .write_all(b"{\"id\":\"3-1\",\"at\":3,\"to")
        .unwrap();
    lab.write("o1", [ran(4, "bốn", "ra")]);
    assert_eq!(lab.whole(&["o1"], ""), ["o1 bốn", "o1 hai", "o1 một"]);
    assert_eq!(lab.output("o1", "4-1").as_deref(), Some("ra"));
    let page = lab.page(&["o1"], Some("o1:4"), "", false);
    assert_eq!(page.items[0].what, "hai");
    let junk = vec![b'z'; 3 * 1024 * 1024];
    open(&lab.root.join("o1.ndjson"))
        .unwrap()
        .write_all(&junk)
        .unwrap();
    lab.write("o1", [ran(5, "năm", "")]);
    assert_eq!(lab.whole(&["o1"], "").len(), 4);
}

/// Pages go by time, so a clock that is put back must not put a line before an older one.
#[test]
fn times_only_grow_also_over_a_restart_and_a_clock_put_back() {
    let lab = Lab::new();
    lab.write("o1", [ran(100, "một", ""), ran(50, "hai", "")]);
    lab.write("o1", [ran(60, "ba", "")]);
    assert_eq!(lab.whole(&["o1"], ""), ["o1 ba", "o1 hai", "o1 một"]);
    assert!(lab.text("o1.ndjson").ends_with('\n'));
    let page = lab.page(&["o1"], None, "", false);
    assert_eq!(
        page.items.iter().map(|line| line.at).collect::<Vec<_>>(),
        [102, 101, 100]
    );
}

#[cfg(unix)]
#[test]
fn a_file_is_for_its_owner_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let lab = Lab::new();
    lab.write("o1", [ran(1, "x", "")]);
    let mode = fs::metadata(lab.root.join("o1.ndjson"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[tokio::test]
async fn a_disk_too_slow_loses_lines_and_the_trace_says_how_many() {
    let lab = Lab::new();
    let writer = Writer::new(lab.root.clone());
    let held = Arc::clone(&writer.last);
    // The disk hangs: nothing is written while this is held, and nothing waits for it.
    let hanging = lock(&held);
    let big = "y".repeat(MAX_WAITING / 4);
    for n in 1..=6 {
        writer.send("o1", vec![ran(n, &format!("lệnh {n}"), &big)]);
    }
    assert!(lock(&writer.queue).bytes <= MAX_WAITING);
    drop(hanging);
    writer.finish().await;
    let all = lab.whole(&["o1"], "");
    assert_eq!(all.len(), 4, "{all:?}");
    assert!(all[0].contains("Bỏ 3 lệnh"), "{all:?}");
    assert_eq!(all[3], "o1 lệnh 1");
}

#[tokio::test]
async fn a_disk_that_refuses_is_said_once_it_takes_lines_again() {
    let lab = Lab::new();
    // A file where the folder should be.
    fs::write(&lab.root, "").unwrap();
    let writer = Writer::new(lab.root.clone());
    writer.send("o1", vec![ran(1, "một", ""), ran(2, "hai", "")]);
    writer.finish().await;
    fs::remove_file(&lab.root).unwrap();
    writer.send("o1", vec![ran(3, "ba", "")]);
    writer.finish().await;
    let all = lab.whole(&["o1"], "");
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all[0].contains("Bỏ 2 lệnh") && all[1] == "o1 ba", "{all:?}");
}

#[test]
fn a_setting_is_hidden_behind_a_line_number_and_a_file_name_too() {
    for line in [
        "     1\tSENDGRID=ab12",
        "     3→SENDGRID=ab12",
        ".env:3:SENDGRID=ab12",
        ".env-4-SENDGRID=ab12",
        "3:SENDGRID=ab12",
        "export SENDGRID=ab12",
        "SENDGRID=ab12",
    ] {
        let shown = crate::conductor::filtered(line);
        assert!(
            shown.contains("SENDGRID=") && !shown.contains("ab12"),
            "{shown}"
        );
    }
    for line in ["cmake -DBUILD=ON ..", "const MAX = 3;", "a.b=c"] {
        assert_eq!(crate::conductor::filtered(line), line);
    }
}

/// The file of a long output is read only when it is one, or the writer would wait for ever.
#[cfg(unix)]
#[test]
fn an_output_that_is_no_plain_file_is_not_opened() {
    let id = pa_os::system::random_uuid().unwrap();
    let folder = std::env::temp_dir()
        .join(format!("pa-own-{id}"))
        .join("tool-results");
    std::fs::create_dir_all(&folder).unwrap();
    let real = folder.join("a.txt");
    std::fs::write(&real, "đủ").unwrap();
    let link = folder.join("b.txt");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let pipe = folder.join("c.txt");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    assert_eq!(super::own_file(&real), Some(("đủ".to_owned(), 0)));
    assert_eq!(
        (super::own_file(&link), super::own_file(&pipe)),
        (None, None)
    );
    std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
}

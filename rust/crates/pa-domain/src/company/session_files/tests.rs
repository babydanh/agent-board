#![expect(
    clippy::disallowed_methods,
    reason = "tests set up real session files and read them back through std::fs"
)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::*;
use crate::company::state::CompanyError;
use crate::company::store::std_fs::StdFs;
use crate::company::store::tests::TempHome;

fn scratch() -> TempHome {
    TempHome::new("omp-files")
}

fn write_file(file: &Path, text: &str) {
    std::fs::write(file, text).unwrap();
}

/// A file time `unix_seconds` after the epoch.
fn at(unix_seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(unix_seconds)
}

const JAN_1: u64 = 1_767_225_600; // 2026-01-01T00:00:00Z
const FEB_1: u64 = 1_769_904_000; // 2026-02-01T00:00:00Z

fn set_mtime(file: &Path, time: SystemTime) {
    std::fs::OpenOptions::new()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn names(listing: &[pa_protocol::messages::OmpSessionEntry]) -> Vec<String> {
    listing
        .iter()
        .map(|e| {
            Path::new(&e.file)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

// Node: "encodes a drive root the way omp does" (win32 only)
#[cfg(windows)]
#[test]
fn encodes_a_drive_root_the_way_omp_does() {
    let name = omp_session_dir_name(
        &StdFs,
        Path::new("D:\\"),
        Path::new("C:\\nowhere-tmp"),
        Path::new("C:\\nowhere-home"),
    );
    assert_eq!(name, "--D----");
}

// Node: "encodes an absolute folder with dashes" (not win32)
#[cfg(not(windows))]
#[test]
fn encodes_an_absolute_folder_with_dashes() {
    let name = omp_session_dir_name(
        &StdFs,
        Path::new("/srv/proj"),
        Path::new("/nowhere-tmp"),
        Path::new("/nowhere-home"),
    );
    assert_eq!(name, "--srv-proj--");
}

// Node: "uses the temp and home scopes for folders inside them"
#[test]
fn uses_the_temp_and_home_scopes_for_folders_inside_them() {
    let dir = scratch();
    let temp_root = dir.0.join("tmp");
    let home = dir.0.join("home");
    let name = |cwd: PathBuf| omp_session_dir_name(&StdFs, &cwd, &temp_root, &home);
    assert_eq!(name(temp_root.join("proj")), "-tmp-proj");
    assert_eq!(name(home.join("work")), "-work");
    // The scope roots themselves have an empty relative part.
    assert_eq!(name(temp_root.clone()), "-tmp");
    assert_eq!(name(home.clone()), "-");
    assert_eq!(name(home.join("a").join("b")), "-a-b");
    // A folder that merely shares a prefix with the root is not inside it.
    let sibling = dir.0.join("home-other");
    assert!(name(sibling).starts_with("--"));
}

#[test]
fn the_session_directory_of_a_folder_sits_under_the_root() {
    let dir = scratch();
    let home = dir.0.join("home");
    let root = dir.0.join("agent").join("sessions");
    let folder = home.join("work");
    let session_dir = omp_session_dir_for_folder(&StdFs, &folder, &root, &dir.0.join("tmp"), &home);
    assert_eq!(session_dir, root.join("-work"));
}

// Node: "honours PI_CODING_AGENT_DIR, then PI_CONFIG_DIR, then the default folder"
#[test]
fn honours_the_agent_dir_then_the_config_dir_then_the_default_folder() {
    let home = Path::new("/home/u");
    let root = |coding_agent_dir, config_dir| {
        omp_sessions_root(
            &OmpEnv {
                coding_agent_dir,
                config_dir,
            },
            home,
        )
    };
    assert_eq!(
        root(Some("/agent"), None),
        Path::new("/agent").join("sessions")
    );
    assert_eq!(
        root(None, Some(".cfg")),
        home.join(".cfg").join("agent").join("sessions")
    );
    assert_eq!(
        root(None, None),
        home.join(".omp").join("agent").join("sessions")
    );
    // An empty PI_CODING_AGENT_DIR counts as unset.
    assert_eq!(
        root(Some(""), None),
        home.join(".omp").join("agent").join("sessions")
    );
}

// Node: "reads a title line from the head of the file, trimmed"
#[test]
fn reads_a_title_line_from_the_head_of_the_file_trimmed() {
    let dir = scratch();
    let file = dir.0.join("titled.jsonl");
    write_file(
        &file,
        "{\"type\":\"title\",\"title\":\"  Thiết kế API  \"}\n",
    );
    assert_eq!(
        read_omp_session_title(&StdFs, &file).as_deref(),
        Some("Thiết kế API")
    );
}

// Node: "reads a title carried by the session header on the second line"
#[test]
fn reads_a_title_carried_by_the_session_header_on_the_second_line() {
    let dir = scratch();
    let file = dir.0.join("header.jsonl");
    write_file(
        &file,
        "{\"type\":\"session\",\"id\":\"s\"}\n{\"type\":\"session\",\"title\":\"Phiên 2\"}\n",
    );
    assert_eq!(
        read_omp_session_title(&StdFs, &file).as_deref(),
        Some("Phiên 2")
    );
}

// Node: "returns nothing for a file without a title or one that cannot be read"
#[test]
fn returns_no_title_for_a_file_without_one_or_one_that_cannot_be_read() {
    let dir = scratch();
    let file = dir.0.join("untitled.jsonl");
    write_file(&file, "{\"type\":\"message\"}\nnot json\n");
    assert_eq!(read_omp_session_title(&StdFs, &file), None);
    assert_eq!(
        read_omp_session_title(&StdFs, &dir.0.join("missing.jsonl")),
        None
    );
    // Only the first two lines are looked at; a blank title and a non-string title are none.
    let third = dir.0.join("third.jsonl");
    write_file(&third, "{}\n{}\n{\"type\":\"title\",\"title\":\"late\"}\n");
    assert_eq!(read_omp_session_title(&StdFs, &third), None);
    let blank = dir.0.join("blank.jsonl");
    write_file(&blank, "{\"type\":\"title\",\"title\":\"   \"}\n");
    assert_eq!(read_omp_session_title(&StdFs, &blank), None);
    let number = dir.0.join("number.jsonl");
    write_file(&number, "{\"type\":\"title\",\"title\":7}\n[1]\n");
    assert_eq!(read_omp_session_title(&StdFs, &number), None);
}

#[test]
fn a_title_is_clipped_to_200_utf16_units_without_splitting_a_pair() {
    let dir = scratch();
    let file = dir.0.join("long.jsonl");
    let title = format!("{}😀{}", "a".repeat(199), "b".repeat(50));
    write_file(
        &file,
        &format!("{{\"type\":\"title\",\"title\":\"{title}\"}}\n"),
    );
    // 199 units, then the pair would need two more: it is dropped rather than split.
    assert_eq!(read_omp_session_title(&StdFs, &file), Some("a".repeat(199)));
    let ascii = dir.0.join("ascii.jsonl");
    write_file(
        &ascii,
        &format!("{{\"type\":\"title\",\"title\":\"{}\"}}\n", "c".repeat(300)),
    );
    assert_eq!(
        read_omp_session_title(&StdFs, &ascii),
        Some("c".repeat(200))
    );
}

// Node: "reads the cwd the session header names"
#[test]
fn reads_the_cwd_the_session_header_names() {
    let dir = scratch();
    let file = dir.0.join("repo.jsonl");
    write_file(
        &file,
        "{\"type\":\"session\",\"id\":\"s\",\"cwd\":\"/work/repo\"}\n",
    );
    assert_eq!(
        read_omp_session_cwd(&StdFs, &file).as_deref(),
        Some("/work/repo")
    );
}

// Node: "answers nothing for a header without a cwd, a cwd off the first line, or an unreadable file"
#[test]
fn answers_no_cwd_for_a_bare_header_an_off_head_cwd_or_an_unreadable_file() {
    let dir = scratch();
    let bare = dir.0.join("bare.jsonl");
    write_file(&bare, "{\"type\":\"session\",\"id\":\"s\"}\n");
    assert_eq!(read_omp_session_cwd(&StdFs, &bare), None);
    let off_head = dir.0.join("off-head.jsonl");
    write_file(
        &off_head,
        "{\"type\":\"message\"}\n{\"type\":\"session\",\"cwd\":\"/work/repo\"}\n",
    );
    assert_eq!(read_omp_session_cwd(&StdFs, &off_head), None);
    assert_eq!(
        read_omp_session_cwd(&StdFs, &dir.0.join("missing.jsonl")),
        None
    );
    let empty = dir.0.join("empty.jsonl");
    write_file(&empty, "{\"type\":\"session\",\"cwd\":\"\"}\n");
    assert_eq!(read_omp_session_cwd(&StdFs, &empty), None);
}

// Node: "lists nothing for a folder that has no session directory yet"
#[test]
fn lists_nothing_for_a_folder_that_has_no_session_directory_yet() {
    let dir = scratch();
    let listing = list_omp_session_files(&StdFs, &[dir.0.join("absent")], &HashMap::new());
    assert_eq!(listing.unwrap(), Vec::new());
}

// Node: "lists only .jsonl files, newest first, with titles and board session links"
#[test]
fn lists_only_jsonl_files_newest_first_with_titles_and_board_session_links() {
    let dir = scratch();
    let sessions = dir.0.join("sessions");
    std::fs::create_dir(&sessions).unwrap();
    let older = sessions.join("older.jsonl");
    let newer = sessions.join("newer.jsonl");
    write_file(&older, "{\"type\":\"title\",\"title\":\"Cũ\"}\n");
    write_file(&newer, "{\"type\":\"message\"}\n");
    write_file(&sessions.join("notes.txt"), "bỏ qua");
    std::fs::create_dir(sessions.join("folder.jsonl")).unwrap();
    set_mtime(&older, at(JAN_1));
    set_mtime(&newer, at(FEB_1));

    let linked = HashMap::from([(comparable_omp_path(&newer), "S-9".to_owned())]);
    let listing = list_omp_session_files(&StdFs, &[sessions], &linked).unwrap();

    assert_eq!(names(&listing), ["newer.jsonl", "older.jsonl"]);
    assert_eq!(listing[0].board_session_id.as_deref(), Some("S-9"));
    assert_eq!(listing[0].size_bytes, 19);
    assert_eq!(listing[0].title, None);
    assert_eq!(listing[0].updated_at, "2026-02-01T00:00:00.000Z");
    assert_eq!(listing[1].title.as_deref(), Some("Cũ"));
    assert_eq!(listing[1].updated_at, "2026-01-01T00:00:00.000Z");
    assert_eq!(listing[1].board_session_id, None);
}

// Node: "merges several directories newest first, and lists a directory named twice once"
#[test]
fn merges_several_directories_newest_first_and_lists_a_directory_named_twice_once() {
    let dir = scratch();
    let first = dir.0.join("first");
    let second = dir.0.join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let older = first.join("older.jsonl");
    let newer = second.join("newer.jsonl");
    write_file(&older, "{}\n");
    write_file(&newer, "{}\n");
    set_mtime(&older, at(JAN_1));
    set_mtime(&newer, at(FEB_1));
    let listing =
        list_omp_session_files(&StdFs, &[second.clone(), first, second], &HashMap::new()).unwrap();
    assert_eq!(names(&listing), ["newer.jsonl", "older.jsonl"]);
}

// Node: "caps the listing at the newest entries"
#[test]
fn caps_the_listing_at_the_newest_entries() {
    let dir = scratch();
    let many = dir.0.join("many");
    std::fs::create_dir(&many).unwrap();
    let total = OMP_SESSION_LIST_LIMIT + 5;
    for index in 0..total {
        let file = many.join(format!("s{index}.jsonl"));
        write_file(&file, "{}\n");
        set_mtime(&file, at(JAN_1 + u64::try_from(index).unwrap()));
    }
    let listing = list_omp_session_files(&StdFs, &[many], &HashMap::new()).unwrap();
    assert_eq!(listing.len(), OMP_SESSION_LIST_LIMIT);
    assert_eq!(names(&listing)[0], format!("s{}.jsonl", total - 1));
}

#[test]
fn a_listed_path_that_is_not_a_directory_is_an_error_not_an_empty_listing() {
    let dir = scratch();
    let file = dir.0.join("plain.txt");
    write_file(&file, "x");
    assert!(list_omp_session_files(&StdFs, &[file], &HashMap::new()).is_err());
}

fn code_of(result: Result<PathBuf, CompanyError>) -> &'static str {
    result.unwrap_err().code
}

// Node: "accepts a .jsonl file inside the folder and returns its resolved path"
#[test]
fn accepts_a_jsonl_file_inside_the_folder_and_returns_its_resolved_path() {
    let dir = scratch();
    let omp = dir.0.join("omp");
    std::fs::create_dir(&omp).unwrap();
    let file = omp.join("saved.jsonl");
    write_file(&file, "{}\n");
    let resolved = assert_omp_session_file_in(&StdFs, &file.to_string_lossy(), &[omp]).unwrap();
    assert_eq!(resolved, file);
}

// Node: "refuses a relative path, a non-.jsonl file, and a file that does not exist"
#[test]
fn refuses_a_relative_path_a_non_jsonl_file_and_a_file_that_does_not_exist() {
    let dir = scratch();
    let omp = dir.0.join("omp");
    std::fs::create_dir(&omp).unwrap();
    let not_session = omp.join("saved.txt");
    write_file(&not_session, "x");
    let dirs = [omp.clone()];
    assert_eq!(
        code_of(assert_omp_session_file_in(&StdFs, "saved.jsonl", &dirs)),
        "omp_session_invalid"
    );
    assert_eq!(
        code_of(assert_omp_session_file_in(
            &StdFs,
            &not_session.to_string_lossy(),
            &dirs
        )),
        "omp_session_invalid"
    );
    let gone = omp.join("gone.jsonl");
    assert_eq!(
        code_of(assert_omp_session_file_in(
            &StdFs,
            &gone.to_string_lossy(),
            &dirs
        )),
        "omp_session_missing"
    );
    // The extension is matched case-insensitively.
    let upper = omp.join("UP.JSONL");
    write_file(&upper, "{}\n");
    assert!(assert_omp_session_file_in(&StdFs, &upper.to_string_lossy(), &dirs).is_ok());
}

// Node: "refuses a file outside the folder, including one reached through .."
#[test]
fn refuses_a_file_outside_the_folder_including_one_reached_through_dot_dot() {
    let dir = scratch();
    let omp = dir.0.join("omp");
    std::fs::create_dir(&omp).unwrap();
    let outside = dir.0.join("outside.jsonl");
    write_file(&outside, "{}\n");
    let dirs = [omp.clone()];
    assert_eq!(
        code_of(assert_omp_session_file_in(
            &StdFs,
            &outside.to_string_lossy(),
            &dirs
        )),
        "omp_session_outside_folder"
    );
    let dotted = omp.join("..").join("outside.jsonl");
    assert_eq!(
        code_of(assert_omp_session_file_in(
            &StdFs,
            &dotted.to_string_lossy(),
            &dirs
        )),
        "omp_session_outside_folder"
    );
    // The directory itself is not "inside" itself.
    assert_eq!(
        code_of(assert_omp_session_file_in(
            &StdFs,
            &omp.to_string_lossy(),
            &dirs
        )),
        "omp_session_invalid"
    );
}

// Node: "accepts a file in any listed directory and refuses one in none of them"
#[test]
fn accepts_a_file_in_any_listed_directory_and_refuses_one_in_none_of_them() {
    let dir = scratch();
    let repo = dir.0.join("repo-sessions");
    let root = dir.0.join("root-sessions");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&root).unwrap();
    let file = repo.join("repo.jsonl");
    write_file(&file, "{}\n");
    let text = file.to_string_lossy();
    assert_eq!(
        assert_omp_session_file_in(&StdFs, &text, &[root.clone(), repo]).unwrap(),
        file
    );
    assert_eq!(
        code_of(assert_omp_session_file_in(&StdFs, &text, &[root])),
        "omp_session_outside_folder"
    );
    // A listed directory that does not exist contains nothing.
    assert_eq!(
        code_of(assert_omp_session_file_in(
            &StdFs,
            &text,
            &[dir.0.join("nope")]
        )),
        "omp_session_outside_folder"
    );
}

// Node: "deletes a .jsonl file that resolves inside one of the roots"
#[test]
fn deletes_a_jsonl_file_that_resolves_inside_one_of_the_roots() {
    let dir = scratch();
    let root = dir.0.join("root");
    std::fs::create_dir(&root).unwrap();
    let file = root.join("owned.jsonl");
    write_file(&file, "{}\n");
    let removed = remove_session_file_within(&StdFs, &file, &[dir.0.join("other"), root]).unwrap();
    assert!(removed);
    assert!(!file.exists());
}

// Node: "leaves a file outside every root, a non-.jsonl file, and a missing file alone"
#[test]
fn leaves_a_file_outside_every_root_a_non_jsonl_file_and_a_missing_file_alone() {
    let dir = scratch();
    let root = dir.0.join("root");
    std::fs::create_dir(&root).unwrap();
    let outside = dir.0.join("outside.jsonl");
    let not_session = root.join("keep.txt");
    write_file(&outside, "{}\n");
    write_file(&not_session, "x");
    let roots = [root.clone()];
    assert!(!remove_session_file_within(&StdFs, &outside, &roots).unwrap());
    assert!(!remove_session_file_within(&StdFs, &not_session, &roots).unwrap());
    assert!(!remove_session_file_within(&StdFs, &root.join("gone.jsonl"), &roots).unwrap());
    assert!(outside.exists());
    assert!(not_session.exists());
}

/// Node: `path.join(home, PI_CONFIG_DIR, 'agent')` concatenates, so an absolute
/// `PI_CONFIG_DIR` still lands under the home (`PathBuf::join` would replace it).
#[test]
fn an_absolute_config_dir_is_joined_under_the_home_as_path_join_does() {
    let root = |home: &Path, config_dir| {
        omp_sessions_root(
            &OmpEnv {
                coding_agent_dir: None,
                config_dir: Some(config_dir),
            },
            home,
        )
    };
    let home = Path::new("/home/x");
    assert_eq!(
        root(home, "/etc/omp"),
        home.join("etc").join("omp").join("agent").join("sessions")
    );
    if cfg!(windows) {
        // Node keeps the drive as a segment Windows cannot open ('C:\\Users\\x\\D:\\cfg'); the
        // port drops it (module Decision).
        assert_eq!(
            root(Path::new(r"C:\Users\x"), r"D:\cfg"),
            Path::new(r"C:\Users\x\cfg\agent\sessions")
        );
        assert_eq!(
            root(Path::new(r"C:\Users\x"), r"\cfg"),
            Path::new(r"C:\Users\x\cfg\agent\sessions")
        );
    }
}

#[cfg(windows)]
use super::paths::dirname;
use super::paths::{basename, extname, join, posix_basename};

#[cfg(windows)]
#[test]
fn join_should_normalise_separators_and_dot_segments_on_windows() {
    assert_eq!(
        join("C:/Users/x/", &[".claude", "skills", "a"]),
        r"C:\Users\x\.claude\skills\a"
    );
    assert_eq!(join(r"C:\a", &["..", "b"]), r"C:\b");
    assert_eq!(join(r"C:\a\", &["", "b"]), r"C:\a\b");
}

#[cfg(not(windows))]
#[test]
fn join_should_normalise_dot_segments_on_unix() {
    assert_eq!(join("/home/x/", &[".claude", "a"]), "/home/x/.claude/a");
    assert_eq!(join("/a/b", &["..", "c"]), "/a/c");
}

#[cfg(windows)]
#[test]
fn basename_should_split_on_both_separators_on_windows() {
    assert_eq!(basename(r"C:\a\b.md"), "b.md");
    assert_eq!(basename("C:/a/b/"), "b");
}

#[cfg(not(windows))]
#[test]
fn basename_should_split_on_slashes_on_unix() {
    assert_eq!(basename("/a/b.md"), "b.md");
}

#[test]
fn posix_basename_should_split_on_slashes_only() {
    assert_eq!(posix_basename("/usr/bin/node"), "node");
    assert_eq!(posix_basename("a/b/"), "b");
    assert_eq!(posix_basename(""), "");
}

#[test]
fn extname_should_follow_node() {
    assert_eq!(extname("a.b.MD"), ".MD");
    assert_eq!(extname(".bashrc"), "");
    assert_eq!(extname("a."), ".");
    assert_eq!(extname("noext"), "");
}

#[cfg(windows)]
#[test]
fn dirname_should_drop_the_last_segment() {
    assert_eq!(dirname(r"C:\a\b"), r"C:\a");
    assert_eq!(dirname(r"C:\a"), r"C:\");
}

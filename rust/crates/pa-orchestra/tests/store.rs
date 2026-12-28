//! What is kept over a restart, and what happens to a broken file.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;

use pa_orchestra::conductor::Conductor;
use pa_orchestra::store::{Content, Store};

fn dir(name: &str) -> PathBuf {
    let id = pa_os::system::random_uuid().unwrap();
    let dir = std::env::temp_dir().join(format!("pa-orchestra-{name}-{id}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn content(name: &str) -> Content {
    Content {
        removed: Vec::new(),
        next: 2,
        orchestras: vec![Conductor::new("o1", name, "C:/x", 3).saved()],
        left: Vec::new(),
    }
}

fn names(content: &Content) -> Vec<String> {
    let conductors = content.orchestras.iter().cloned().map(Conductor::restore);
    conductors.map(|c| c.name().to_owned()).collect()
}

#[test]
fn a_restart_reads_what_was_saved() {
    let dir = dir("restart");
    let path = dir.join("deeper").join("orchestra.json");
    assert_eq!(
        Store::new(path.clone()).load().unwrap().orchestras.len(),
        0,
        "no file yet"
    );
    Store::new(path.clone()).save(&content("Cáo")).unwrap();
    Store::new(path.clone()).save(&content("Cú")).unwrap();
    let back = Store::new(path).load().unwrap();
    assert_eq!((back.next, names(&back)), (2, vec!["Cú".to_owned()]));
    assert_eq!(
        std::fs::read_dir(dir.join("deeper")).unwrap().count(),
        2,
        "the file and its last good copy; no temporary file stays"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_corrupt_file_is_set_aside_not_overwritten() {
    let dir = dir("corrupt");
    let path = dir.join("orchestra.json");
    std::fs::write(&path, "{\"next\": 1, \"orch").unwrap();
    let store = Store::new(path.clone());
    assert!(store.load().unwrap().orchestras.is_empty());
    assert!(!path.exists());
    store.save(&content("Mới")).unwrap();
    let aside: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension()
                .is_some_and(|kind| kind.to_string_lossy().starts_with("corrupt-"))
        })
        .collect();
    assert_eq!(
        std::fs::read_to_string(&aside[0]).unwrap(),
        "{\"next\": 1, \"orch"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_corrupt_file_gives_way_to_the_last_good_copy() {
    let dir = dir("copy");
    let path = dir.join("orchestra.json");
    Store::new(path.clone()).save(&content("Cáo")).unwrap();
    std::fs::write(&path, "{\"next\": ").unwrap();
    let back = Store::new(path.clone()).load().unwrap();
    assert_eq!(names(&back), ["Cáo"]);
    // It is the file again, so the next start reads it too.
    let again = Store::new(path).load().unwrap();
    assert_eq!(names(&again), ["Cáo"]);
    let kept = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().contains("corrupt-"))
        .unwrap();
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "{\"next\": ");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_that_cannot_be_read_is_an_error_not_an_empty_start() {
    let dir = dir("unreadable");
    let path = dir.join("orchestra.json");
    std::fs::create_dir(&path).unwrap();
    assert!(Store::new(path).load().is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn concurrent_writes_leave_one_whole_file() {
    let dir = dir("concurrent");
    let path = dir.join("orchestra.json");
    let store = Arc::new(Store::new(path.clone()));
    let writers: Vec<_> = (0..8)
        .map(|n| {
            // Half share one store, half open their own, as a second app would.
            let store = if n % 2 == 0 {
                Arc::clone(&store)
            } else {
                Arc::new(Store::new(path.clone()))
            };
            std::thread::spawn(move || {
                for _ in 0..20 {
                    store.save(&content(&format!("{n}").repeat(2000))).unwrap();
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().unwrap();
    }
    assert_eq!(names(&store.load().unwrap())[0].len(), 2000);
    // The file and its last good copy.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

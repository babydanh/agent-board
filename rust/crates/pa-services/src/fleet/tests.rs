//! Unit tests of the fleet port: the generation rule of the service and the command key file.

use std::path::Path;
use std::time::Duration;

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pa-fleet-{name}-{}", hub::random_uuid()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn tmp_files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp"))
        .collect()
}

#[test]
fn command_key_is_created_once_and_never_replaced() {
    let dir = temp_dir("key");
    let file = dir.join(".pixel-agents").join("fleet-command-key.pem");
    let (first, created) = hub::ensure_command_key(&file).expect("created");
    assert!(created);
    assert!(first.starts_with("-----BEGIN PRIVATE KEY-----"));
    let (again, created_again) = hub::ensure_command_key(&file).expect("read");
    assert_eq!((again.as_str(), created_again), (first.as_str(), false));
    assert_eq!(
        tmp_files(file.parent().expect("parent")),
        Vec::<String>::new()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&file).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_key_written_by_another_process_is_read_as_it_is() {
    let dir = temp_dir("theirs");
    let file = dir.join("fleet-command-key.pem");
    let theirs = hub::ensure_command_key(&dir.join("other.pem"))
        .expect("key")
        .0;
    std::fs::write(&file, &theirs).expect("write");
    assert_eq!(
        hub::ensure_command_key(&file).expect("read"),
        (theirs, false)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn concurrent_creators_end_with_one_key() {
    let dir = temp_dir("race");
    let file = dir.join("fleet-command-key.pem");
    let keys: Vec<(String, bool)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| hub::ensure_command_key(&file).expect("key")))
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("join"))
            .collect()
    });
    assert_eq!(keys.iter().filter(|(_, created)| *created).count(), 1);
    assert!(keys.iter().all(|(pem, _)| *pem == keys[0].0));
    assert_eq!(tmp_files(&dir), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_volume_without_hard_links_still_gets_the_key_written_once() {
    let dir = temp_dir("nolink");
    let file = dir.join("fleet-command-key.pem");
    let unsupported =
        |_: &Path, _: &Path| Err(std::io::Error::from(std::io::ErrorKind::Unsupported));
    let (pem, created) = hub::ensure_command_key_with(&file, unsupported).expect("created");
    assert!(created);
    assert_eq!(std::fs::read_to_string(&file).expect("written"), pem);
    assert_eq!(tmp_files(&dir), Vec::<String>::new());
    // Never replaced afterwards.
    assert_eq!(
        hub::ensure_command_key_with(&file, unsupported).expect("read"),
        (pem, false)
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Admits `call` for generation 1 and ends it with one reply of `size` bytes.
fn finish(fleet: &Fleet, call: &str, size: usize) {
    let key = (1, call.to_owned());
    lock(&fleet.shared.requests).by_call.insert(
        key.clone(),
        Record {
            socket: "s".to_owned(),
            frames: Vec::new(),
            bytes: 0,
            done: false,
            tasks: Vec::new(),
        },
    );
    let (sender, _frames) = tokio::sync::mpsc::unbounded_channel();
    let out = Out {
        shared: Arc::clone(&fleet.shared),
        key,
        sender,
    };
    out.send(
        json!({ "type": "fleetHistory", "text": "x".repeat(size) }),
        true,
    );
}

/// TC-RAM-FLEET-01: a kept reply takes the room of its text. The byte cap counts text, so a kept
/// tree of small values held several times the cap.
#[tokio::test]
async fn a_finished_reply_takes_about_the_room_its_byte_count_says() {
    let fleet = Fleet::new(Registry::new().hub(), None, None);
    let key = (1, "c".to_owned());
    lock(&fleet.shared.requests).by_call.insert(
        key.clone(),
        Record {
            socket: "s".to_owned(),
            frames: Vec::new(),
            bytes: 0,
            done: false,
            tasks: Vec::new(),
        },
    );
    let (sender, frames) = tokio::sync::mpsc::unbounded_channel();
    drop(frames);
    let out = Out {
        shared: Arc::clone(&fleet.shared),
        key: key.clone(),
        sender,
    };
    let ((), _, held) = crate::alloc_probe::heap_of(|| {
        let row = |n: u32| json!({ "id": n, "a": "x", "b": null, "c": true });
        let rows: Vec<Value> = (0..2_000).map(row).collect();
        out.send(json!({ "type": "fleetSnapshot", "rows": rows }), true);
    });
    let counted = lock(&fleet.shared.requests).by_call[&key].bytes;
    assert!(held < counted * 2, "{held} held for {counted} counted");
}

#[tokio::test]
async fn finished_replies_kept_for_a_resync_are_capped_in_bytes() {
    let fleet = Fleet::new(Registry::new().hub(), None, None);
    for n in 0..40 {
        finish(&fleet, &format!("c{n}"), 1024 * 1024);
    }
    let requests = lock(&fleet.shared.requests);
    let kept: usize = requests.by_call.values().map(|record| record.bytes).sum();
    assert!(kept <= 32 * 1024 * 1024, "{kept} bytes kept");
    assert!(requests.by_call.contains_key(&(1, "c39".to_owned())));
    assert!(!requests.by_call.contains_key(&(1, "c0".to_owned())));
    assert_eq!(requests.finished.len(), requests.by_call.len());
}

#[tokio::test]
async fn status_reads_the_replies_back_from_an_index_one_page_at_a_time() {
    let fleet = Fleet::new(Registry::new().hub(), None, None);
    let key = (1, "c".to_owned());
    lock(&fleet.shared.requests).by_call.insert(
        key.clone(),
        Record {
            socket: "s".to_owned(),
            frames: Vec::new(),
            bytes: 0,
            done: false,
            tasks: Vec::new(),
        },
    );
    let (sender, _frames) = tokio::sync::mpsc::unbounded_channel();
    let out = Out {
        shared: Arc::clone(&fleet.shared),
        key,
        sender,
    };
    for n in 0..3 {
        let text = "x".repeat(3 * 1024 * 1024);
        out.send(
            json!({ "type": "fleetHistory", "n": n, "text": text }),
            n == 2,
        );
    }
    let page = |from: usize| {
        let status = fleet.status(1, &json!({ "calls": [{ "callId": "c", "from": from }] }));
        let entry = status["calls"][0].clone();
        let indexes: Vec<u64> = entry["replies"]
            .as_array()
            .expect("replies")
            .iter()
            .filter_map(|frame| frame["index"].as_u64())
            .collect();
        (
            indexes,
            entry["more"] == json!(true),
            entry["state"].clone(),
        )
    };
    // A 16 MiB frame cap on the pipe: one page never holds the whole history.
    assert_eq!(page(0), (vec![0], true, json!("done")));
    assert_eq!(page(1), (vec![1], true, json!("done")));
    assert_eq!(page(2), (vec![2], false, json!("done")));
    assert_eq!(page(3), (vec![], false, json!("done")));
}

#[tokio::test]
async fn a_generation_closed_between_the_check_and_the_write_records_nothing() {
    let fleet = Fleet::new(Registry::new().hub(), None, None);
    // `Service::call` saw generation 3 open; its close runs before `handle` takes the lock.
    fleet.shared.close_generation(3);
    let params = json!({ "callId": "c", "socketId": "s", "msg": { "type": "fleetCommandHistoryRequest", "requestId": "r" } });
    assert!(matches!(
        fleet.handle(3, &params),
        Err(RpcError::NotConnected)
    ));
    let guard = json!({ "scriptPath": "g.mjs", "node": "node", "roots": [] });
    assert!(matches!(
        fleet.local_guard_start(3, &guard),
        Err(RpcError::NotConnected)
    ));
    let requests = lock(&fleet.shared.requests);
    assert!(requests.by_call.is_empty() && requests.guards.is_empty());
}

/// A child the slice starts dies with the host: it is in the host's kill-on-close job.
#[cfg(windows)]
#[tokio::test]
async fn spawned_children_join_the_hosts_kill_on_close_job() {
    let mut child = tokio::process::Command::new("cmd")
        .args(["/c", "ping", "-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn");
    instabox::contain(&child);
    let pid = child.id().expect("pid");
    assert!(
        instabox::children_job()
            .expect("job")
            .contains(pid)
            .expect("query")
    );
    let _ = child.kill().await;
}

/// A program that runs for half a minute.
fn long_running() -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        let cmd = pa_os::system::system_program("cmd.exe");
        (
            cmd.to_string_lossy().into_owned(),
            ["/d", "/c", "ping -n 30 127.0.0.1 >NUL"]
                .map(str::to_owned)
                .to_vec(),
        )
    }
    #[cfg(unix)]
    {
        (
            "/bin/sh".to_owned(),
            vec!["-c".to_owned(), "sleep 30".to_owned()],
        )
    }
}

#[tokio::test]
async fn a_cloud_terminal_node_never_heard_of_is_killed_even_when_the_pipe_broke() {
    // No peer: the pipe broke as `terminal.opened` went out, which is why the announce failed.
    let hub = Registry::new().hub();
    let terminal = Terminal::for_tests(hub.clone());
    let fleet = Fleet::new(hub, None, Some(Arc::clone(&terminal)));
    let (file, args) = long_running();
    let pid = terminal.spawn_for_tests(1, 7, "r1", file, args);
    assert!(terminal.is_live_for_tests(1, 7));
    let port = Terminals {
        shared: Arc::clone(&fleet.shared),
        generation: 1,
    };
    let opened = Opened {
        id: 7,
        serial: "r1".to_owned(),
        pid: json!(pid),
    };
    port.dispose(&opened).await;
    let ended = tokio::time::timeout(Duration::from_secs(15), async {
        while terminal.is_live_for_tests(1, 7) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(ended.is_ok(), "the ssh terminal outlived its dispose");
}

#[tokio::test]
async fn a_peer_without_a_generation_runs_nothing() {
    let fleet = Fleet::new(Registry::new().hub(), None, None);
    let answer = fleet
        .call(
            "handle",
            json!({ "callId": "c", "socketId": "s", "msg": { "type": "fleetRequest" } }),
        )
        .await;
    assert!(matches!(answer, Err(RpcError::NotConnected)));
}

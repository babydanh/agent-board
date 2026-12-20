//! Unit tests of the fleet port: the generation rule of the service and the command key file.

use std::path::Path;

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

//! `CompanyOwnership` (`server/src/company/companyOwnership.ts`): exactly one writer per
//! company folder. The owner holds `owner.json` in the folder's namespace, created exclusively
//! (Node's format, so a Node board and a Rust board see each other); every other process is a
//! follower. A live `rust-instance.lock` of another process is a writer too (design §12b.4.8).
//! Fail-closed: a live pid (ours included) means follower, a dead pid is reclaimed, a torn
//! descriptor blocks until it is older than 5 s.
//!
//! Scope: one [`Ownership`] per owned folder; dropping it releases the descriptor if it is
//! still ours (same nonce).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

/// `COMPANY_OWNER_DESCRIPTOR_FILE`.
pub const DESCRIPTOR_FILE: &str = "owner.json";
/// `RUST_INSTANCE_LOCK_FILE`.
pub const RUST_INSTANCE_LOCK_FILE: &str = "rust-instance.lock";
/// `COMPANY_LOCK_DESCRIPTOR_RETRIES` × `COMPANY_LOCK_DESCRIPTOR_RETRY_MS`.
const RETRIES: u32 = 20;
const RETRY_DELAY: Duration = Duration::from_millis(25);
/// `COMPANY_LOCK_TORN_DESCRIPTOR_MS`.
const TORN_AFTER: Duration = Duration::from_secs(5);

/// Whether a pid names a live process (an `EPERM` process counts as live).
pub type PidAlive = dyn Fn(u32) -> bool + Send + Sync;

/// This process owns the folder until the value is dropped.
#[derive(Debug)]
pub struct Ownership {
    path: PathBuf,
    nonce: String,
}

/// What `acquire` decided.
#[derive(Debug)]
pub enum Role {
    /// This process is the folder's only writer.
    Owner(Ownership),
    /// Another live process writes the folder.
    Follower,
}

impl Ownership {
    /// The instance nonce the broker authenticates with.
    #[must_use]
    pub fn nonce(&self) -> &str {
        &self.nonce
    }
}

/// `acquire`: the owner role for the namespace at `namespace_dir`, or follower.
///
/// # Errors
/// The namespace cannot be created or the descriptor cannot be written.
pub fn acquire(namespace_dir: &Path, alive: &PidAlive) -> std::io::Result<Role> {
    std::fs::create_dir_all(namespace_dir)?;
    if rust_instance_holds(namespace_dir, alive) {
        return Ok(Role::Follower);
    }
    let path = namespace_dir.join(DESCRIPTOR_FILE);
    for _ in 0..RETRIES {
        if let Some(owned) = create_descriptor(&path)? {
            // Read again after the create: a Rust start between the two reads must not leave two writers.
            if rust_instance_holds(namespace_dir, alive) {
                drop(owned);
                return Ok(Role::Follower);
            }
            return Ok(Role::Owner(owned));
        }
        let Ok(seen) = std::fs::read(&path) else {
            continue; // removed meanwhile: try the create again
        };
        match parse_descriptor(&seen) {
            Some((pid, _)) if pid_alive(pid, alive) => return Ok(Role::Follower),
            Some(_) => reclaim(&path, &seen),
            None if is_stale(&path) => reclaim(&path, &seen),
            None => std::thread::sleep(RETRY_DELAY),
        }
    }
    Ok(Role::Follower)
}

/// Reclaims a dead or torn descriptor only if it is still the one read as `seen`: it is first
/// renamed aside (atomic), so a successor that replaced it in between is put back, never
/// deleted (two boards reclaiming the same dead owner must not both become owners).
fn reclaim(path: &Path, seen: &[u8]) {
    let Ok(suffix) = crate::discovery::random_uuid() else {
        return;
    };
    let aside = path.with_extension(format!("json.reclaim-{suffix}"));
    if std::fs::rename(path, &aside).is_err() {
        return; // gone already, or another reclaimer has it
    }
    if std::fs::read(&aside).is_ok_and(|now| now != seen) {
        // A successor's descriptor: back in place unless yet another one was created meanwhile.
        let _ = std::fs::hard_link(&aside, path);
    }
    remove(&aside);
}

fn remove(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn pid_alive(pid: i64, alive: &PidAlive) -> bool {
    u32::try_from(pid).is_ok_and(|pid| pid > 0 && alive(pid))
}

/// `isStaleUnparsableDescriptor`.
fn is_stale(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > TORN_AFTER))
}

/// `readDescriptor`: the pid and nonce, or `None` when the file is missing or torn.
fn read_descriptor(path: &Path) -> Option<(i64, String)> {
    parse_descriptor(&std::fs::read(path).ok()?)
}

fn parse_descriptor(bytes: &[u8]) -> Option<(i64, String)> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let pid = value.get("pid")?.as_i64()?;
    let nonce = value["instanceNonce"].as_str().unwrap_or("").to_owned();
    Some((pid, nonce))
}

/// `rustInstanceHolds`: another live process's Rust instance writes this folder. Our own pid
/// is not a holder: the registry opens a folder once per process (Node asks its host instead).
fn rust_instance_holds(namespace_dir: &Path, alive: &PidAlive) -> bool {
    let path = namespace_dir.join(RUST_INSTANCE_LOCK_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let pid = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| v.get("pid").and_then(Value::as_f64));
    let Some(pid) = pid else {
        return !is_stale(&path);
    };
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a pid; a fraction is no pid"
    )]
    let pid = pid as i64;
    pid != i64::from(std::process::id()) && pid_alive(pid, alive)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// When this process started (first asked), for `processStartTime`.
fn process_start_ms() -> i64 {
    static START: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *START.get_or_init(now_ms)
}

/// `createDescriptor`: `None` when the file already exists.
fn create_descriptor(path: &Path) -> std::io::Result<Option<Ownership>> {
    let nonce = crate::discovery::random_uuid()?;
    let descriptor = json!({
        "protocolVersion": 1,
        "pid": std::process::id(),
        "processStartTime": process_start_ms(),
        "instanceNonce": nonce,
        "brokerEndpoint": Value::Null,
        "acquiredAt": pa_domain::company::work_items::js::to_iso_string(now_ms()),
    });
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(None),
        Err(error) => return Err(error),
    };
    let owned = Ownership {
        path: path.to_path_buf(),
        nonce,
    };
    let text = serde_json::to_string_pretty(&descriptor).unwrap_or_default();
    // On a failed write the descriptor is ours and torn: dropping `owned` removes it.
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    Ok(Some(owned))
}

impl Drop for Ownership {
    /// `release`: only our descriptor is removed; a successor's nonce differs.
    fn drop(&mut self) {
        if read_descriptor(&self.path).is_some_and(|(_, nonce)| nonce == self.nonce) {
            remove(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn namespace(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pa-owner-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn is_owner(role: &Role) -> bool {
        matches!(role, Role::Owner(_))
    }

    /// TC-OWNER-01: one owner per folder; a second claim (any live pid) is a follower; the
    /// owner's release frees the folder; a dead owner's descriptor is reclaimed.
    #[test]
    fn one_owner_at_a_time_and_a_dead_owner_is_reclaimed() {
        let dir = namespace("one");
        let all_alive = |_: u32| true;
        let first = acquire(&dir, &all_alive).expect("acquire");
        assert!(is_owner(&first));
        let text = std::fs::read_to_string(dir.join(DESCRIPTOR_FILE)).expect("descriptor");
        let descriptor: Value = serde_json::from_str(&text).expect("json");
        assert_eq!(descriptor["pid"], json!(std::process::id()));
        assert_eq!(descriptor["protocolVersion"], 1);
        assert_eq!(descriptor["brokerEndpoint"], Value::Null);
        assert!(!is_owner(&acquire(&dir, &all_alive).expect("second")));
        drop(first);
        assert!(!dir.join(DESCRIPTOR_FILE).exists(), "released");
        let held = acquire(&dir, &all_alive).expect("again");
        assert!(is_owner(&held));
        std::mem::forget(held); // a crashed owner leaves its descriptor behind
        let none_alive = |_: u32| false;
        assert!(is_owner(&acquire(&dir, &none_alive).expect("reclaim")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TC-OWNER-03: a reclaim never deletes a descriptor that replaced the one it read.
    #[test]
    fn a_reclaim_keeps_a_successors_descriptor() {
        let dir = namespace("reclaim");
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join(DESCRIPTOR_FILE);
        std::fs::write(&path, br#"{"pid":7,"instanceNonce":"successor"}"#).expect("successor");
        reclaim(&path, br#"{"pid":5,"instanceNonce":"dead"}"#);
        assert_eq!(
            std::fs::read(&path).expect("kept"),
            br#"{"pid":7,"instanceNonce":"successor"}"#.to_vec()
        );
        reclaim(&path, br#"{"pid":7,"instanceNonce":"successor"}"#);
        assert!(!path.exists(), "the descriptor read was not reclaimed");
        let leftovers = std::fs::read_dir(&dir).expect("dir").count();
        assert_eq!(leftovers, 0, "a reclaim file was left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A torn descriptor blocks while it is fresh; a successor's descriptor survives our release;
    /// another process's live Rust instance lock makes us a follower.
    #[test]
    fn torn_descriptors_successors_and_rust_locks_are_respected() {
        let dir = namespace("torn");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join(DESCRIPTOR_FILE), "{").expect("torn");
        assert!(!is_owner(&acquire(&dir, &|_| true).expect("torn")));
        std::fs::remove_file(dir.join(DESCRIPTOR_FILE)).expect("clear");
        let owner = acquire(&dir, &|_| true).expect("owner");
        std::fs::write(
            dir.join(DESCRIPTOR_FILE),
            r#"{"pid":1,"instanceNonce":"other"}"#,
        )
        .expect("successor");
        drop(owner);
        assert!(
            dir.join(DESCRIPTOR_FILE).exists(),
            "a successor's descriptor was removed"
        );
        std::fs::remove_file(dir.join(DESCRIPTOR_FILE)).expect("clear");
        let other = std::process::id() + 1;
        std::fs::write(
            dir.join(RUST_INSTANCE_LOCK_FILE),
            format!(r#"{{"pid":{other}}}"#),
        )
        .expect("lock");
        assert!(!is_owner(&acquire(&dir, &|_| true).expect("rust lock")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! The listing of session files and the two guarded operations on a client or recorded path.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use pa_protocol::messages::OmpSessionEntry;

use super::{comparable_omp_path, read_omp_session_title, within};
use crate::company::policy::paths::lexical_resolve;
use crate::company::state::CompanyError;
use crate::company::store::FileStore;

/// Most entries one listing returns; the newest come first.
pub const OMP_SESSION_LIST_LIMIT: usize = 200;

const SESSION_FILE_EXTENSION: &str = ".jsonl";

/// A session file of one directory with its stat, as the listing sees it.
struct SessionFileStat {
    file: PathBuf,
    modified: SystemTime,
    size: u64,
}

/// The `.jsonl` files one directory holds, with their stats. A missing directory holds none.
fn stat_session_files_in(fs: &impl FileStore, dir: &Path) -> io::Result<Vec<SessionFileStat>> {
    let names = match fs.list_dir(dir) {
        Ok(names) => names,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let stats = names
        .iter()
        .filter(|name| name.ends_with(SESSION_FILE_EXTENSION))
        .filter_map(|name| {
            let file = lexical_resolve(None, &dir.join(name));
            if !fs.is_file(&file) {
                return None;
            }
            let modified = fs.modified(&file).ok()?;
            let size = fs.len(&file).ok()?;
            Some(SessionFileStat {
                file,
                modified,
                size,
            })
        })
        .collect();
    Ok(stats)
}

/// `Date.toISOString` of a file time (milliseconds, UTC, clamped at the epoch).
fn iso_millis(time: SystemTime) -> String {
    let millis = time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    });
    let days = millis.div_euclid(86_400_000);
    let in_day = millis.rem_euclid(86_400_000);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        in_day / 3_600_000,
        in_day / 60_000 % 60,
        in_day / 1000 % 60,
        in_day % 1000
    )
}

/// List the session files of several folder directories, newest first, capped at
/// [`OMP_SESSION_LIST_LIMIT`]. `board_session_by_file` maps comparable paths to the board session
/// already holding that file. A missing directory lists nothing, and a directory named twice by
/// two spellings lists once.
///
/// # Errors
/// A directory that cannot be listed for a reason other than "not found".
pub fn list_omp_session_files<S: BuildHasher>(
    fs: &impl FileStore,
    dirs: &[PathBuf],
    board_session_by_file: &HashMap<String, String, S>,
) -> io::Result<Vec<OmpSessionEntry>> {
    // Like a JS Map: a repeated key keeps its first position and takes the last value.
    let mut unique: Vec<(String, &PathBuf)> = Vec::new();
    for dir in dirs {
        let key = comparable_omp_path(dir);
        match unique.iter_mut().find(|(existing, _)| *existing == key) {
            Some(slot) => slot.1 = dir,
            None => unique.push((key, dir)),
        }
    }
    let mut found = Vec::new();
    for (_, dir) in unique {
        found.extend(stat_session_files_in(fs, dir)?);
    }
    found.sort_by_key(|entry| Reverse(entry.modified));
    found.truncate(OMP_SESSION_LIST_LIMIT);
    Ok(found
        .into_iter()
        .map(|entry| OmpSessionEntry {
            title: read_omp_session_title(fs, &entry.file),
            updated_at: iso_millis(entry.modified),
            size_bytes: i64::try_from(entry.size).unwrap_or(i64::MAX),
            board_session_id: board_session_by_file
                .get(&comparable_omp_path(&entry.file))
                .cloned(),
            file: entry.file.to_string_lossy().into_owned(),
        })
        .collect())
}

/// Whether `child` is strictly inside `parent`, both already canonical.
fn is_strictly_inside(child: &Path, parent: &Path) -> bool {
    within(parent, child).is_some_and(|relative| !relative.is_empty())
}

fn has_session_extension(file: &str) -> bool {
    file.to_lowercase().ends_with(SESSION_FILE_EXTENSION)
}

/// Prove `file` is an existing `.jsonl` file inside one of `dirs` and return its resolved path. The
/// check runs on realpaths, so a symlink or `..` that leaves every directory is refused.
///
/// # Errors
/// `omp_session_invalid` (not an absolute `.jsonl` path), `omp_session_outside_folder` (not inside
/// any directory), `omp_session_missing` (no such file).
pub fn assert_omp_session_file_in(
    fs: &impl FileStore,
    file: &str,
    dirs: &[PathBuf],
) -> Result<PathBuf, CompanyError> {
    let path = Path::new(file);
    if !(path.is_absolute() || path.has_root()) || !has_session_extension(file) {
        return Err(CompanyError::new(
            "omp_session_invalid",
            "Phiên OMP phải là đường dẫn tuyệt đối tới một file .jsonl.",
        ));
    }
    let resolved = lexical_resolve(None, path);
    let real_file = fs.canonicalize(&resolved).ok();
    // A file that does not exist has no links to follow, so its lexical path decides.
    let location = real_file.as_deref().unwrap_or(&resolved);
    let inside = dirs
        .iter()
        .filter_map(|dir| fs.canonicalize(dir).ok())
        .any(|real_dir| is_strictly_inside(location, &real_dir));
    if !inside {
        return Err(CompanyError::new(
            "omp_session_outside_folder",
            "Phiên OMP này không nằm trong thư mục phiên của workspace hiện tại.",
        ));
    }
    match real_file {
        Some(real) if fs.is_file(&real) => Ok(resolved),
        _ => Err(CompanyError::new(
            "omp_session_missing",
            "Không tìm thấy file phiên OMP đó.",
        )),
    }
}

/// Delete one session file, but only when it resolves inside one of `roots`. A file outside every
/// root, or one that is not a `.jsonl`, is left alone and the call reports `false`: a path read
/// from a record is never trusted blindly.
///
/// # Errors
/// The delete itself failing.
pub fn remove_session_file_within(
    fs: &impl FileStore,
    file: &Path,
    roots: &[PathBuf],
) -> io::Result<bool> {
    if !has_session_extension(&file.to_string_lossy()) {
        return Ok(false);
    }
    let resolved = lexical_resolve(None, file);
    let Ok(real_file) = fs.canonicalize(&resolved) else {
        return Ok(false);
    };
    for root in roots {
        if fs
            .canonicalize(root)
            .is_ok_and(|real_root| is_strictly_inside(&real_file, &real_root))
        {
            fs.remove_file(&resolved)?;
            return Ok(true);
        }
    }
    Ok(false)
}

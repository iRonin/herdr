use std::io::Write;
use std::path::{Path, PathBuf};

use tracing::warn;

use super::snapshot::{
    parse_history_snapshot, parse_snapshot, snapshot_file_version, SessionHistorySnapshot,
    SessionSnapshot, SNAPSHOT_VERSION,
};

pub(super) fn session_path() -> PathBuf {
    crate::session::data_dir().join("session.json")
}

fn session_history_path() -> PathBuf {
    crate::session::data_dir().join("session-history.json")
}

// Follow symlinks manually so a write through a (possibly dangling) symlink
// lands on the target. `fs::canonicalize` requires the target to exist, which
// excludes the dangling-symlink case stow users hit on the very first save.
fn resolve_write_target(path: &Path) -> std::io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..16 {
        let meta = match std::fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(_) => return Ok(current),
        };
        if !meta.file_type().is_symlink() {
            return Ok(current);
        }
        let link = std::fs::read_link(&current)?;
        current = if link.is_absolute() {
            link
        } else {
            current
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(link)
        };
    }
    Ok(current)
}

pub(super) fn save_to_path(path: &Path, snapshot: &SessionSnapshot) -> std::io::Result<()> {
    // A saved launch env can be a secret: such a file is written readable by its owner only. Any other save creates the file
    // exactly as upstream does.
    save_json_to_path(
        path,
        snapshot,
        super::launch_env::carries_launch_env(snapshot),
    )
}

fn save_json_to_path<T: serde::Serialize>(
    path: &Path,
    snapshot: &T,
    private: bool,
) -> std::io::Result<()> {
    let target = resolve_write_target(path)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(snapshot)?;
    let tmp_path = target.with_extension("json.tmp");
    let mut temporary = if private {
        // A file made by an earlier save that never finished keeps the mode it was created with, so it is removed first and the
        // new one is created private, which fails when one is in the way.
        match std::fs::remove_file(&tmp_path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        crate::platform::create_config_temporary(&tmp_path, true)?
    } else {
        std::fs::File::create(&tmp_path)?
    };
    // A rename can survive a hard crash before unflushed file contents reach disk.
    let result = temporary
        .write_all(json.as_bytes())
        .and_then(|()| temporary.sync_all());
    drop(temporary);
    if let Err(err) = result.and_then(|()| crate::platform::replace_file(&tmp_path, &target)) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    crate::platform::sync_parent_directory(target.parent().unwrap_or_else(|| Path::new(".")))
}

pub(super) fn save_history_to_path(
    path: &Path,
    history: Option<&SessionHistorySnapshot>,
) -> std::io::Result<()> {
    match history {
        Some(history) => save_json_to_path(path, history, false),
        None => clear_path(path),
    }
}

pub(super) fn clear_path(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

pub fn clear_history() {
    let path = session_history_path();
    if let Err(err) = clear_path(&path) {
        crate::logging::session_clear_failed(&path, &err.to_string());
    }
}

pub fn load() -> Option<SessionSnapshot> {
    let path = session_path();
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            tracing::info!(
                event = "persist.restore", subsystem = "persist", outcome = "missing",
                path = %path.display(), "session file is missing"
            );
            return None;
        }
        Err(err) => {
            warn!(
                event = "persist.restore", subsystem = "persist", outcome = "read_error",
                path = %path.display(), err = %err, "failed to read session file"
            );
            return None;
        }
    };
    match parse_snapshot(&content) {
        Ok(snapshot) => Some(snapshot),
        Err(err) => {
            if let Some(version) = snapshot_file_version(&content) {
                if version > SNAPSHOT_VERSION {
                    warn!(
                        event = "persist.restore", subsystem = "persist", outcome = "unsupported_version",
                        path = %path.display(), file_version = version, supported = SNAPSHOT_VERSION,
                        "session file is from a newer herdr version, ignoring"
                    );
                    return None;
                }
            }
            warn!(
                event = "persist.restore", subsystem = "persist", outcome = "parse_error",
                path = %path.display(), err = %err, "failed to parse session file, ignoring"
            );
            None
        }
    }
}

pub fn load_history() -> Option<SessionHistorySnapshot> {
    load_history_from(&session_history_path(), &session_path())
}

fn load_history_from(path: &Path, session_path: &Path) -> Option<SessionHistorySnapshot> {
    if !path.exists() {
        return None;
    }
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) => {
            warn!(err = %err, "failed to read session history file");
            return None;
        }
    };
    match parse_history_snapshot(&content) {
        Ok(snapshot) => {
            if legacy_history_is_stale(&snapshot, path, session_path) {
                warn!(
                    "Ignoring pane history written by an older herdr: it is older than the saved session"
                );
                return None;
            }
            Some(snapshot)
        }
        Err(err) => {
            if let Some(version) = snapshot_file_version(&content) {
                if version > SNAPSHOT_VERSION {
                    warn!(
                        file_version = version,
                        supported = SNAPSHOT_VERSION,
                        "session history file is from a newer herdr version, ignoring"
                    );
                    return None;
                }
            }
            warn!(err = %err, "failed to parse session history file, ignoring");
            None
        }
    }
}

/// True when a history file without a layout fingerprint cannot be shown to come from the same save as `session.json`.
///
/// Such a file is matched to the saved session by structure and raw pane id, and a raw id names the same pane only within one
/// server process. The writer renames `session.json` into place first and the history file second, in one save, so a pair from
/// one save has a history file at least as new as the session file. A history file that is older comes from an earlier save (a
/// later write of it failed), and a time that cannot be read proves nothing: both are stale. A history file with a
/// fingerprint is never judged by its age: the fingerprint decides, at restore.
fn legacy_history_is_stale(
    snapshot: &SessionHistorySnapshot,
    history: &Path,
    session: &Path,
) -> bool {
    if snapshot.layout_fingerprint.is_some() {
        return false;
    }
    let modified = |path: &Path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    };
    match (modified(history), modified(session)) {
        (Some(history), Some(session)) => history < session,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::snapshot::{
        PaneHistorySnapshot, TabHistorySnapshot, WorkspaceHistorySnapshot,
    };
    use crate::test_support::TestTempPath;

    fn temp_session_path(name: &str) -> TestTempPath {
        let unique = format!(
            "herdr-session-tests-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        TestTempPath::owns_root(root.clone(), root.join("session.json"))
    }

    fn temp_session_paths(name: &str) -> (TestTempPath, TestTempPath) {
        let session = temp_session_path(name);
        let history = session.sibling("session-history.json");
        (session, history)
    }

    fn empty_snapshot() -> SessionSnapshot {
        SessionSnapshot {
            version: SNAPSHOT_VERSION,
            workspaces: vec![],
            active: None,
            selected: 0,
            sidebar_width: Some(26),
            sidebar_section_split: Some(0.5),
            collapsed_space_keys: std::collections::HashSet::new(),
        }
    }

    fn history_snapshot(secret: &str) -> SessionHistorySnapshot {
        SessionHistorySnapshot {
            version: SNAPSHOT_VERSION,
            layout_fingerprint: None,
            workspaces: vec![WorkspaceHistorySnapshot {
                tabs: vec![TabHistorySnapshot {
                    panes: std::collections::HashMap::from([(
                        0,
                        PaneHistorySnapshot {
                            ansi: secret.to_string(),
                            lines: 1,
                        },
                    )]),
                }],
            }],
        }
    }

    fn set_modified(path: &Path, at: std::time::SystemTime) {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    /// A saved session and a history file beside it, the history written with `fingerprint`.
    fn saved_pair(name: &str, fingerprint: Option<&str>) -> (TestTempPath, TestTempPath) {
        let (session_path, history_path) = temp_session_paths(name);
        save_to_path(&session_path, &empty_snapshot()).unwrap();
        let mut history = history_snapshot("saved screen");
        history.layout_fingerprint = fingerprint.map(String::from);
        save_history_to_path(&history_path, Some(&history)).unwrap();
        (session_path, history_path)
    }

    fn at(seconds: u64, nanos: u32) -> std::time::SystemTime {
        // A fixed instant whose nanoseconds are not round, so a comparison that drops them is seen.
        std::time::UNIX_EPOCH + std::time::Duration::new(seconds, nanos)
    }

    #[test]
    fn a_history_file_without_a_fingerprint_older_than_the_session_is_not_loaded() {
        // Both writers rename the session first and the history second, so a history file from the same save is never
        // older than the session file. An older one comes from an earlier save: its raw pane ids may name other panes.
        let session_time = at(1_700_000_000, 123_456_789);
        let cases = [
            (
                "a second newer",
                session_time + std::time::Duration::from_secs(1),
                true,
            ),
            (
                "a nanosecond newer",
                session_time + std::time::Duration::from_nanos(1),
                true,
            ),
            ("the same instant", session_time, true),
            (
                "a nanosecond older",
                session_time - std::time::Duration::from_nanos(1),
                false,
            ),
            (
                "a second older",
                session_time - std::time::Duration::from_secs(1),
                false,
            ),
            (
                "an hour older",
                session_time - std::time::Duration::from_secs(3600),
                false,
            ),
        ];
        for (name, history_time, loaded) in cases {
            let (session_path, history_path) = saved_pair("legacy-age", None);
            set_modified(&session_path, session_time);
            set_modified(&history_path, history_time);
            assert_eq!(
                load_history_from(&history_path, &session_path).is_some(),
                loaded,
                "history without a fingerprint, written {name} than the session"
            );
        }
    }

    #[test]
    fn a_history_file_with_a_fingerprint_is_loaded_whatever_its_age() {
        // The fingerprint decides for such a file, at restore. Its age never rejects it here.
        let (session_path, history_path) = saved_pair("fingerprinted-age", Some("0123abcd"));
        set_modified(&session_path, at(1_700_000_000, 0));
        set_modified(&history_path, at(1_600_000_000, 0));
        assert!(load_history_from(&history_path, &session_path).is_some());
    }

    #[test]
    fn a_history_file_without_a_fingerprint_is_not_loaded_when_the_session_time_is_unknown() {
        // Without the session's time the file cannot be shown to belong to it: the answer is upstream's, no history.
        let (session_path, history_path) = saved_pair("unknown-session-time", None);
        clear_path(&session_path).unwrap();
        assert!(load_history_from(&history_path, &session_path).is_none());
    }

    #[test]
    fn save_to_paths_writes_pane_history_only_to_history_file() {
        let (session_path, history_path) = temp_session_paths("split-history");

        save_to_path(&session_path, &empty_snapshot()).unwrap();
        save_history_to_path(&history_path, Some(&history_snapshot("split-secret"))).unwrap();

        let session = std::fs::read_to_string(&session_path).unwrap();
        let history = std::fs::read_to_string(&history_path).unwrap();
        assert!(!session.contains("split-secret"));
        assert!(!session.contains("history"));
        assert!(history.contains("split-secret"));
    }

    #[cfg(windows)]
    #[test]
    fn failed_replacement_preserves_saved_files_and_retries() {
        use std::os::windows::fs::OpenOptionsExt;

        let (session_path, history_path) = temp_session_paths("failed-replacement");
        save_to_path(&session_path, &empty_snapshot()).unwrap();
        save_history_to_path(&history_path, Some(&history_snapshot("old history"))).unwrap();

        for path in [&session_path, &history_path] {
            let original = std::fs::read(path).unwrap();
            let locked = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
                .open(path)
                .unwrap();
            let mut changed = empty_snapshot();
            changed.selected = 7;
            let save = || {
                if path == &session_path {
                    save_to_path(path, &changed)
                } else {
                    save_history_to_path(path, Some(&history_snapshot("new history")))
                }
            };
            assert!(save().is_err());
            assert_eq!(std::fs::read(path).unwrap(), original);
            assert!(!path.with_extension("json.tmp").exists());

            drop(locked);
            save().unwrap();
            assert!(!path.with_extension("json.tmp").exists());
        }

        assert_eq!(
            parse_snapshot(&std::fs::read_to_string(&session_path).unwrap())
                .unwrap()
                .selected,
            7
        );
        let history = std::fs::read_to_string(&history_path).unwrap();
        assert!(history.contains("new history"));
        assert!(!history.contains("old history"));
        std::fs::remove_dir_all(session_path.parent().unwrap()).unwrap();
    }

    #[test]
    fn save_to_paths_removes_stale_history_when_history_is_disabled() {
        let (session_path, history_path) = temp_session_paths("clear-history");
        save_to_path(&session_path, &empty_snapshot()).unwrap();
        save_history_to_path(&history_path, Some(&history_snapshot("stale-secret"))).unwrap();

        save_history_to_path(&history_path, None).unwrap();

        assert!(session_path.exists());
        assert!(!history_path.exists());
    }

    #[test]
    fn clear_path_removes_existing_session_file() {
        let path = temp_session_path("clear-existing");
        save_to_path(&path, &empty_snapshot()).unwrap();

        clear_path(&path).unwrap();

        assert!(!path.exists());
    }

    #[test]
    fn clear_path_ignores_missing_session_file() {
        let path = temp_session_path("clear-missing");

        clear_path(&path).unwrap();

        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn save_to_path_preserves_existing_symlink() {
        let target = temp_session_path("symlink-target");
        let link = target.with_file_name("link.json");
        save_to_path(&target, &empty_snapshot()).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let mut snap = empty_snapshot();
        snap.selected = 7;
        save_to_path(&link, &snap).unwrap();

        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        let parsed = parse_snapshot(&std::fs::read_to_string(&target).unwrap()).unwrap();
        assert_eq!(parsed.selected, 7);
    }

    #[cfg(unix)]
    #[test]
    fn save_to_path_writes_through_dangling_symlink() {
        let target = temp_session_path("dangling-target");
        let link = target.with_file_name("link.json");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        save_to_path(&link, &empty_snapshot()).unwrap();

        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn save_to_path_resolves_relative_symlink() {
        let session = temp_session_path("relative-symlink");
        let dir = session.parent().unwrap();
        std::fs::create_dir_all(dir).unwrap();
        let target = dir.join("real.json");
        let link = dir.join("link.json");
        std::os::unix::fs::symlink("real.json", &link).unwrap();

        save_to_path(&link, &empty_snapshot()).unwrap();

        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(target.exists());
    }
}

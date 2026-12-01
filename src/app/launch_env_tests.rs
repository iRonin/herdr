//! `[session] restore_pane_launch_env` in a running server: what a save writes, and what a pane that starts its shell later (a
//! restored pane that resumes an agent) is given. The restore itself is tested in `persist::restore`, the creation paths in
//! `app::api::launch_env_tests`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;

const WAIT: Duration = Duration::from_secs(30);

fn test_app() -> App {
    let (_api_tx, api_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut app = App::new(
        &crate::config::Config::default(),
        crate::app::AppPolicy::TEST,
        None,
        api_rx,
        crate::api::EventHub::default(),
    );
    app.state.shell_mode = crate::config::ShellModeConfig::NonLogin;
    app
}

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "herdr-launch-env-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    // Resolved, so a path a shell prints equals the one the test names (macOS /var is a link).
    std::fs::canonicalize(dir).unwrap()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

/// Runs `body` with an app that saves to a scratch config folder, and one two-pane workspace whose first pane remembers `first`
/// and whose second pane remembers `second`. The tests that save hold the config-env lock, which other modules' tests take with
/// `unwrap()`: a failing assertion must not poison it for them, so the lock and the environment are released before the panic
/// goes on.
fn with_saving_app(
    first: &[(&str, &str)],
    second: &[(&str, &str)],
    setting: &[&str],
    body: impl FnOnce(&mut App),
) {
    let guard = crate::config::test_config_env_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous_config_home = std::env::var_os("XDG_CONFIG_HOME");
    let previous_session = std::env::var_os(crate::session::SESSION_ENV_VAR);
    let config_home = scratch_dir("save");
    std::env::set_var("XDG_CONFIG_HOME", &config_home);
    std::env::remove_var(crate::session::SESSION_ENV_VAR);
    let mut app = test_app();
    app.policy.persist_session = true;
    app.state.restore_pane_launch_env = names(setting);
    let mut workspace = crate::workspace::Workspace::test_new("saves");
    let first_pane = workspace.tabs[0].root_pane;
    let second_pane = workspace.test_split(ratatui::layout::Direction::Horizontal);
    let terminal_ids: Vec<_> = [first_pane, second_pane]
        .into_iter()
        .map(|pane| workspace.terminal_id(pane).cloned().unwrap())
        .collect();
    app.state.workspaces = vec![workspace];
    app.state.active = Some(0);
    app.state.ensure_test_terminals();
    for (terminal_id, env) in terminal_ids.iter().zip([first, second]) {
        app.state.terminals.get_mut(terminal_id).unwrap().launch_env = pairs(env);
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(&mut app)));
    restore_var("XDG_CONFIG_HOME", previous_config_home);
    restore_var(crate::session::SESSION_ENV_VAR, previous_session);
    let _ = std::fs::remove_dir_all(&config_home);
    drop(guard);
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

/// Puts an environment variable back the way it was before a test changed it.
fn restore_var(name: &str, previous: Option<std::ffi::OsString>) {
    match previous {
        Some(value) => std::env::set_var(name, value),
        None => std::env::remove_var(name),
    }
}

fn session_text() -> String {
    std::fs::read_to_string(crate::session::data_dir().join("session.json")).unwrap_or_default()
}

/// The pairs the saved layout holds, one map per pane, in a fixed order.
fn saved_pairs() -> Vec<std::collections::BTreeMap<String, String>> {
    let snapshot = crate::persist::load().expect("a layout was saved");
    let mut panes: Vec<_> = snapshot.workspaces[0].tabs[0]
        .panes
        .values()
        .map(|pane| pane.launch_env.clone())
        .collect();
    panes.sort();
    panes
}

fn map(list: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    pairs(list).into_iter().collect()
}

/// The full save (the autosave and the one at a stop) writes the pairs the setting lists, and no other pair reaches the file.
#[test]
fn a_full_save_writes_the_listed_pairs_and_never_the_others() {
    with_saving_app(
        &[("ZDOTDIR", "/minimal/zsh"), ("SECRET", "s3cr3t-value")],
        &[("SECRET", "s3cr3t-value")],
        &["ZDOTDIR"],
        |app| {
            app.save_session_now();

            assert_eq!(
                saved_pairs(),
                vec![map(&[]), map(&[("ZDOTDIR", "/minimal/zsh")])]
            );
            let text = session_text();
            assert!(!text.contains("SECRET"), "{text}");
            assert!(!text.contains("s3cr3t-value"), "{text}");
        },
    );
}

/// The layout-only checkpoint a pane's end takes is a save too: a restart right after it must have the pairs.
#[test]
fn the_layout_checkpoint_before_a_pane_exit_writes_the_pairs_too() {
    with_saving_app(&[("ZDOTDIR", "/minimal/zsh")], &[], &["ZDOTDIR"], |app| {
        app.checkpoint_session_layout_before_pane_exit();

        assert_eq!(
            saved_pairs(),
            vec![map(&[]), map(&[("ZDOTDIR", "/minimal/zsh")])]
        );
    });
}

/// The default is upstream's behaviour: with the setting empty nothing is written, and session.json has no such key at all.
#[test]
fn with_the_default_setting_a_save_carries_no_launch_env() {
    with_saving_app(
        &[("ZDOTDIR", "/minimal/zsh")],
        &[("LANG", "C")],
        &[],
        |app| {
            app.save_session_now();
            app.checkpoint_session_layout_before_pane_exit();

            let text = session_text();
            assert!(!text.is_empty(), "nothing was saved");
            assert!(!text.contains("launch_env"), "{text}");
            assert!(!text.contains("/minimal/zsh"), "{text}");
        },
    );
}

/// The save follows the live setting: a name taken out of it is gone from the file at the next save, and a name put in is
/// written then.
#[test]
fn the_next_save_follows_a_change_of_the_setting() {
    with_saving_app(
        &[("ZDOTDIR", "/minimal/zsh"), ("LANG", "C")],
        &[],
        &["ZDOTDIR"],
        |app| {
            app.save_session_now();
            assert_eq!(
                saved_pairs(),
                vec![map(&[]), map(&[("ZDOTDIR", "/minimal/zsh")])]
            );

            app.state.restore_pane_launch_env = names(&["LANG"]);
            app.save_session_now();
            assert_eq!(saved_pairs(), vec![map(&[]), map(&[("LANG", "C")])]);

            app.state.restore_pane_launch_env = Vec::new();
            app.save_session_now();
            assert!(!session_text().contains("launch_env"));
        },
    );
}

/// The permission bits of the saved session file.
fn session_mode() -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(crate::session::data_dir().join("session.json"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777
}

/// The permission bits a plain `File::create` gives a new file in `dir`: what upstream's save gives `session.json`, whatever the
/// umask is.
fn plain_create_mode(dir: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    let probe = dir.join("mode-probe");
    std::fs::File::create(&probe).unwrap();
    let mode = std::fs::metadata(&probe).unwrap().permissions().mode() & 0o777;
    std::fs::remove_file(&probe).unwrap();
    mode
}

/// A saved session that holds launch-env pairs may hold a value that is a secret, so the file is readable by its owner only,
/// whatever was there before: `session.json` is otherwise created like any file, and it is written through a temporary file
/// beside it, which is renamed over it. A leftover temporary file keeps the mode it has when it is opened again, so the save
/// removes it first. Both the full save and the layout-only checkpoint write it.
#[test]
fn a_save_that_writes_launch_env_pairs_makes_session_json_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    with_saving_app(&[("ZDOTDIR", "/minimal/zsh")], &[], &["ZDOTDIR"], |app| {
        let dir = crate::session::data_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let open_the_files = || {
            // The session file of an earlier save and the temporary file of a save that never finished, both open to others.
            for name in ["session.json", "session.json.tmp"] {
                let path = dir.join(name);
                std::fs::write(&path, "{}").unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
        };

        open_the_files();
        app.save_session_now();
        assert!(session_text().contains("ZDOTDIR"), "{}", session_text());
        assert_eq!(session_mode(), 0o600, "after the full save");

        open_the_files();
        app.checkpoint_session_layout_before_pane_exit();
        assert!(session_text().contains("ZDOTDIR"), "{}", session_text());
        assert_eq!(session_mode(), 0o600, "after the checkpoint");
    });
}

/// The upstream row: a save that writes no pair, with the default setting or with a setting no pane has a variable for, leaves
/// the mode of the file to the system, as upstream's save does.
#[test]
fn a_save_that_writes_no_launch_env_leaves_the_mode_of_session_json_as_upstream_makes_it() {
    for setting in [&[][..], &["ZDOTDIR"][..]] {
        with_saving_app(&[("LANG", "C")], &[], setting, |app| {
            app.save_session_now();
            assert!(!session_text().contains("launch_env"), "{}", session_text());
            assert_eq!(
                session_mode(),
                plain_create_mode(&crate::session::data_dir()),
                "setting {setting:?}"
            );
        });
    }
}

/// A shell that writes two variables it was started with into `env-seen` of its working directory and then waits for input.
fn recording_shell(dir: &Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    let shell = dir.join("recording-shell");
    std::fs::write(
        &shell,
        "#!/bin/sh\necho \"a=[$RESTORE_TEST_A] b=[$RESTORE_TEST_B]\" > env-seen.tmp && mv env-seen.tmp env-seen\nexec cat > /dev/null\n",
    )
    .unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    shell.display().to_string()
}

async fn seen(dir: &Path) -> String {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Ok(text) = std::fs::read_to_string(dir.join("env-seen")) {
            return text.trim().to_string();
        }
        assert!(
            Instant::now() < deadline,
            "the shell never recorded its environment in {}",
            dir.display()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// What a pane that waits to resume an agent starts its shell with, given what its terminal remembers and the setting now.
async fn started_with(remembered: &[(&str, &str)], setting: &[&str]) -> String {
    let dir = scratch_dir("deferred");
    let mut app = test_app();
    app.state.default_shell = recording_shell(&dir);
    app.state.restore_pane_launch_env = names(setting);
    let workspace = crate::workspace::Workspace::test_new("resumed");
    let pane_id = workspace.tabs[0].root_pane;
    let terminal_id = workspace.terminal_id(pane_id).cloned().unwrap();
    app.state.workspaces = vec![workspace];
    app.state.active = Some(0);
    app.state.ensure_test_terminals();
    let terminal = app.state.terminals.get_mut(&terminal_id).unwrap();
    terminal.cwd = dir.clone();
    terminal.launch_env = pairs(remembered);
    terminal.pending_agent_resume_plan = Some(crate::agent_resume::AgentResumePlan {
        agent: "codex".into(),
        argv: vec!["fake-agent".into()],
        dedupe_key: format!("launch-env-{terminal_id}"),
        reported: false,
    });
    assert!(app.start_pending_agent_resume_for_terminal(&terminal_id, 24, 80, true));
    let text = seen(&dir).await;
    super::api::test_support::shutdown_test_runtimes(&mut app);
    let _ = std::fs::remove_dir_all(&dir);
    text
}

/// The start of a restored agent pane is where the pairs matter for the fleet: the shell that types the resume command must
/// have them, and only those the setting lists now (a reload may have taken a name out since the restore).
#[tokio::test]
async fn a_pane_that_resumes_an_agent_starts_its_shell_with_the_remembered_pairs_the_setting_lists()
{
    let remembered = [("RESTORE_TEST_A", "/a"), ("RESTORE_TEST_B", "b")];
    assert_eq!(
        started_with(&remembered, &["RESTORE_TEST_A"]).await,
        "a=[/a] b=[]"
    );
    assert_eq!(
        started_with(&remembered, &["RESTORE_TEST_A", "RESTORE_TEST_B"]).await,
        "a=[/a] b=[b]"
    );
}

/// The upstream row: with the default setting the shell of a resumed pane starts with none of the pairs, whatever its terminal
/// remembers.
#[tokio::test]
async fn with_the_default_setting_a_pane_that_resumes_an_agent_starts_without_the_pairs() {
    let remembered = [("RESTORE_TEST_A", "/a"), ("RESTORE_TEST_B", "b")];
    assert_eq!(started_with(&remembered, &[]).await, "a=[] b=[]");
}

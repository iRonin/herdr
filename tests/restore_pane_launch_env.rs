//! `[session] restore_pane_launch_env`, end to end with a real server and real shells: a tab created with `--env` keeps the pairs
//! the setting lists across a stop and a start, and across a live handoff followed by a stop and a start, and the pairs it does
//! not list are never written to the saved session.
//!
//! Each world starts with one pane (`p1`) in the saved layout. The test then creates a tab, `p2`, with two variables:
//! `HERDR_RESTORE_MARK`, which the setting lists, and `HERDR_UNLISTED_MARK`, which it never does.
#![cfg(unix)]

pub mod support;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WAIT: Duration = Duration::from_secs(30);

/// Numbers the questions put to a shell, so that an answer left on a pane's screen by an earlier question is never taken for
/// the answer to this one.
static QUESTIONS: AtomicUsize = AtomicUsize::new(0);

const LISTED: &str = "HERDR_RESTORE_MARK";
const UNLISTED: &str = "HERDR_UNLISTED_MARK";
const UNLISTED_VALUE: &str = "unlisted-value-must-not-reach-the-file";
const INHERITED_VALUE: &str = "inherited-value-must-not-reach-the-file";

struct World {
    base: PathBuf,
    config_home: PathBuf,
    runtime_dir: PathBuf,
    socket: PathBuf,
    data_dir: PathBuf,
}

impl World {
    /// `setting` is the line for `[session]`, or `None` to leave the key out.
    fn new(setting: Option<&str>) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = PathBuf::from(format!(
            "/tmp/herdr-launchenv-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&base).unwrap();
        let base = fs::canonicalize(base).unwrap();
        let config_home = base.join("config");
        let runtime_dir = base.join("runtime");
        let socket = runtime_dir.join("herdr.sock");
        let data_dir = config_home.join(if cfg!(debug_assertions) {
            "herdr-dev"
        } else {
            "herdr"
        });
        fs::create_dir_all(&data_dir).unwrap();
        for name in ["p1", "p2"] {
            fs::create_dir_all(base.join(name)).unwrap();
        }
        support::register_runtime_dir(&runtime_dir);

        let world = Self {
            base,
            config_home,
            runtime_dir,
            socket,
            data_dir,
        };
        let setting_line = setting.map(|line| format!("{line}\n")).unwrap_or_default();
        fs::write(
            world.data_dir.join("config.toml"),
            format!(
                "onboarding = false\n[terminal]\ndefault_shell = \"/bin/sh\"\nshell_mode = \"non_login\"\n[session]\nstartup_per_agent_delay_ms = 0\n{setting_line}"
            ),
        )
        .unwrap();
        let snapshot = serde_json::json!({
            "version": 3, "active": 0, "selected": 0,
            "workspaces": [
                {"id": "w1", "custom_name": "one", "identity_cwd": world.base.join("p1"),
                 "tabs": [{"layout": {"Pane": 1}, "panes": {"1": {"cwd": world.base.join("p1")}},
                           "zoomed": false, "focused": 1, "root_pane": 1}]}
            ]
        });
        fs::write(world.session_file(), snapshot.to_string()).unwrap();
        world
    }

    fn session_file(&self) -> PathBuf {
        self.data_dir.join("session.json")
    }

    fn saved_text(&self) -> String {
        fs::read_to_string(self.session_file()).unwrap_or_default()
    }

    fn start(&self) -> Server {
        self.start_inheriting(&[])
    }

    /// Starts the server with `inherited` set in its own environment, which every pane's shell then inherits.
    fn start_inheriting(&self, inherited: &[(&str, &str)]) -> Server {
        let mut command = Command::new(env!("CARGO_BIN_EXE_herdr"));
        // A shell inside a herdr pane exports HERDR_* variables (HERDR_SOCKET_PATH names the developer's live server):
        // strip every one, then set the few this test means to pass.
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("HERDR_") {
                command.env_remove(name);
            }
        }
        command
            .arg("server")
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_RUNTIME_DIR", &self.runtime_dir)
            .env("HERDR_SOCKET_PATH", &self.socket)
            .env("SHELL", "/bin/sh")
            .env_remove("HERDR_CLIENT_SOCKET_PATH")
            .env_remove("HERDR_STARTUP_CWD")
            .env_remove("HERDR_SESSION")
            .env_remove("HERDR_ENV")
            .env_remove(LISTED)
            .env_remove(UNLISTED);
        command.envs(inherited.iter().copied());
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        support::register_spawned_herdr_pid(Some(child.id()));
        support::wait_for_socket(&self.socket, Duration::from_secs(10));
        Server { child, gone: false }
    }

    fn api(&self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let mut stream = UnixStream::connect(&self.socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        writeln!(
            stream,
            "{}",
            serde_json::json!({"id": "t", "method": method, "params": params})
        )
        .unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// Every pane the server lists: (the last part of its directory, its pane id).
    fn panes(&self) -> Vec<(String, String)> {
        let mut panes: Vec<_> = self.api("pane.list", serde_json::json!({}))["result"]["panes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pane| {
                let cwd = pane["cwd"].as_str().unwrap_or_default();
                (
                    cwd.rsplit('/').next().unwrap_or_default().to_string(),
                    pane["pane_id"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        panes.sort();
        panes
    }

    fn wait_until(&self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}; panes: {:?}\n{}",
                self.panes(),
                self.diagnostics()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn pane_id_of(&self, name: &str) -> String {
        self.wait_until(&format!("pane {name} to be listed"), |w| {
            w.panes().iter().any(|(pane_name, _)| pane_name == name)
        });
        self.panes()
            .into_iter()
            .find(|(pane_name, _)| pane_name == name)
            .unwrap()
            .1
    }

    fn diagnostics(&self) -> String {
        let log = fs::read_to_string(self.data_dir.join("herdr-server.log")).unwrap_or_default();
        let interesting: Vec<&str> = log
            .lines()
            .filter(|line| {
                ["pane", "session", "persist", "stop", "handoff"]
                    .iter()
                    .any(|word| line.to_lowercase().contains(word))
            })
            .collect();
        format!(
            "saved layout: {}\nserver log ({} of {} lines):\n{}",
            self.saved_text(),
            interesting.len(),
            log.lines().count(),
            interesting.join("\n")
        )
    }

    /// Creates the tab `p2` with the two variables, the way `herdr tab create --env` does.
    fn create_tab_with_env(&self) {
        let created = self.api(
            "tab.create",
            serde_json::json!({
                "cwd": self.base.join("p2"),
                "focus": false,
                "env": {(LISTED): "x", (UNLISTED): UNLISTED_VALUE},
            }),
        );
        assert!(created.get("error").is_none(), "{created}");
    }

    /// What the shell of the pane `name` sees of the two variables: asks the shell itself and reads its answer. The typed
    /// command is echoed with the `$` still in it, so only the line without a `$` is the answer.
    fn env_seen_by(&self, name: &str) -> String {
        let pane_id = self.pane_id_of(name);
        let tag = format!("ANSWER{}", QUESTIONS.fetch_add(1, Ordering::SeqCst));
        let sent = self.api(
            "pane.send_text",
            serde_json::json!({
                "pane_id": pane_id,
                "text": format!("echo \"{tag} mark=[${LISTED}] other=[${UNLISTED}]\""),
            }),
        );
        assert!(sent.get("error").is_none(), "{sent}");
        let sent = self.api(
            "pane.send_keys",
            serde_json::json!({"pane_id": pane_id, "keys": ["Enter"]}),
        );
        assert!(sent.get("error").is_none(), "{sent}");
        let deadline = Instant::now() + WAIT;
        loop {
            let read = self.api(
                "pane.read",
                serde_json::json!({"pane_id": pane_id, "source": "recent", "lines": 200}),
            );
            let text = read["result"]["read"]["text"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            if let Some(line) = text
                .lines()
                .find(|line| line.starts_with(&format!("{tag} ")) && !line.contains('$'))
            {
                return line.replacen(&tag, "ANSWER", 1);
            }
            assert!(
                Instant::now() < deadline,
                "the shell of {name} never answered; it showed:\n{text}\n{}",
                self.diagnostics()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        support::cleanup_test_base(&self.base);
    }
}

struct Server {
    child: Child,
    /// The child has been waited for: its pid may be reused, so it must not be signalled again.
    gone: bool,
}

impl Server {
    /// A stop through the API, then waits for the process to end. The stop saves the layout.
    fn stop(mut self, world: &World) {
        let stopped = world.api("server.stop", serde_json::json!({}));
        assert!(stopped.get("error").is_none(), "{stopped}");
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "{status:?}");
                return;
            }
            assert!(Instant::now() < deadline, "the server did not stop");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// A live handoff through the API: the server starts a replacement, hands every pane over and ends.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn live_handoff(mut self, world: &World) -> HandedOffServer {
        let before =
            support::herdr_server_pids_for_runtime_dir(&world.runtime_dir).unwrap_or_default();
        let moved = world.api("server.live_handoff", serde_json::json!({}));
        assert!(moved.get("error").is_none(), "{moved}");
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "the old server ended with {status:?}");
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the old server did not end after the handoff"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        let old_pid = self.child.id();
        support::unregister_spawned_herdr_pid(Some(old_pid));
        self.gone = true;
        let deadline = Instant::now() + WAIT;
        let replacement = loop {
            let pids =
                support::herdr_server_pids_for_runtime_dir(&world.runtime_dir).unwrap_or_default();
            if let Some(pid) = pids
                .iter()
                .copied()
                .find(|pid| *pid != old_pid && !before.contains(pid))
            {
                break pid;
            }
            assert!(
                Instant::now() < deadline,
                "no replacement server appeared; servers: {pids:?}"
            );
            std::thread::sleep(Duration::from_millis(25));
        };
        support::wait_for_socket(&world.socket, Duration::from_secs(10));
        HandedOffServer { pid: replacement }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.gone {
            return;
        }
        let pid = self.child.id();
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                support::unregister_spawned_herdr_pid(Some(pid));
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        support::unregister_spawned_herdr_pid(Some(pid));
    }
}

/// The server that took over the panes in a live handoff. It is not a child of the test, so it is stopped through the API and
/// waited for by its pid.
#[cfg(any(target_os = "linux", target_os = "macos"))]
struct HandedOffServer {
    pid: u32,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl HandedOffServer {
    fn stop(self, world: &World) {
        let stopped = world.api("server.stop", serde_json::json!({}));
        assert!(stopped.get("error").is_none(), "{stopped}");
        let deadline = Instant::now() + WAIT;
        while !process_is_gone(self.pid) {
            assert!(
                Instant::now() < deadline,
                "the replacement server did not stop"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

/// True when no live process has this pid (a zombie that nobody has reaped yet counts as gone).
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn process_is_gone(pid: u32) -> bool {
    if unsafe { libc::kill(pid as libc::pid_t, 0) } != 0 {
        return true;
    }
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            stat.rsplit(')')
                .next()
                .map(|rest| rest.trim_start().to_string())
        })
        .is_some_and(|rest| rest.starts_with('Z'))
}

fn listing_the_mark() -> String {
    format!("restore_pane_launch_env = [\"{LISTED}\"]")
}

/// The setting lists one of the two variables: the shell of the new tab has both before the stop, and after the restart it has
/// the listed one only. The saved layout holds the listed pair and never any part of the other.
#[test]
fn a_restart_gives_a_pane_back_the_listed_variable_and_never_writes_the_other() {
    let world = World::new(Some(&listing_the_mark()));
    let server = world.start();
    world.create_tab_with_env();
    assert_eq!(
        world.env_seen_by("p2"),
        format!("ANSWER mark=[x] other=[{UNLISTED_VALUE}]"),
        "the tab was not created with both variables\n{}",
        world.diagnostics()
    );
    server.stop(&world);

    let saved = world.saved_text();
    assert!(
        saved.contains(LISTED),
        "the listed pair was not saved: {saved}"
    );
    assert!(
        !saved.contains(UNLISTED),
        "an unlisted name reached the file: {saved}"
    );
    assert!(
        !saved.contains(UNLISTED_VALUE),
        "an unlisted value reached the file: {saved}"
    );

    let server = world.start();
    assert_eq!(
        world.env_seen_by("p2"),
        "ANSWER mark=[x] other=[]",
        "{}",
        world.diagnostics()
    );
    // The pane that was in the layout without any `--env` has none now either.
    assert_eq!(world.env_seen_by("p1"), "ANSWER mark=[] other=[]");
    server.stop(&world);

    // The restored pane remembered its pair, so the next save wrote it again and a second restart still has it.
    assert!(
        world.saved_text().contains(LISTED),
        "{}",
        world.saved_text()
    );
    let server = world.start();
    assert_eq!(world.env_seen_by("p2"), "ANSWER mark=[x] other=[]");
    server.stop(&world);
}

/// The default is upstream's behaviour: with the key left out nothing is written and a restart gives the pane none of its
/// variables. The same flow as above, so a pass here is the control for the row above.
#[test]
fn without_the_setting_nothing_is_saved_and_a_restart_gives_no_variables() {
    let world = World::new(None);
    let server = world.start();
    world.create_tab_with_env();
    assert_eq!(
        world.env_seen_by("p2"),
        format!("ANSWER mark=[x] other=[{UNLISTED_VALUE}]"),
        "{}",
        world.diagnostics()
    );
    server.stop(&world);

    let saved = world.saved_text();
    assert!(!saved.contains("launch_env"), "{saved}");
    assert!(!saved.contains(LISTED), "{saved}");
    assert!(!saved.contains(UNLISTED_VALUE), "{saved}");

    let server = world.start();
    assert_eq!(
        world.env_seen_by("p2"),
        "ANSWER mark=[] other=[]",
        "{}",
        world.diagnostics()
    );
    server.stop(&world);
}

/// A live handoff gives the new server the pane's process and the pairs the old one saved. The new server's first save must
/// still write them, or the restart after the handoff loses them.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_live_handoff_keeps_the_listed_variable_for_the_next_restart() {
    let world = World::new(Some(&listing_the_mark()));
    let server = world.start();
    world.create_tab_with_env();
    assert_eq!(
        world.env_seen_by("p2"),
        format!("ANSWER mark=[x] other=[{UNLISTED_VALUE}]")
    );
    let handed_over = server.live_handoff(&world);
    // The pane's process is the old one: it still has both variables.
    assert_eq!(
        world.env_seen_by("p2"),
        format!("ANSWER mark=[x] other=[{UNLISTED_VALUE}]"),
        "{}",
        world.diagnostics()
    );
    handed_over.stop(&world);

    let saved = world.saved_text();
    assert!(
        saved.contains(LISTED),
        "the server that took over the panes did not save the listed pair: {saved}"
    );
    assert!(!saved.contains(UNLISTED_VALUE), "{saved}");

    let server = world.start();
    assert_eq!(
        world.env_seen_by("p2"),
        "ANSWER mark=[x] other=[]",
        "{}",
        world.diagnostics()
    );
    server.stop(&world);
}

/// A variable the server inherited from the environment it was started in reaches the shell of every pane, but the caller did not
/// give it to the pane, so it is no launch env: with the setting listing its name, a save still writes nothing and a restart
/// gives nothing back. The shell of the new tab shows the variable, so the test could see it if it were written.
#[test]
fn a_listed_variable_the_server_inherited_is_never_written() {
    let world = World::new(Some(&listing_the_mark()));
    let server = world.start_inheriting(&[(LISTED, INHERITED_VALUE)]);
    let created = world.api(
        "tab.create",
        serde_json::json!({"cwd": world.base.join("p2"), "focus": false}),
    );
    assert!(created.get("error").is_none(), "{created}");
    assert_eq!(
        world.env_seen_by("p2"),
        format!("ANSWER mark=[{INHERITED_VALUE}] other=[]"),
        "the shell did not inherit the variable\n{}",
        world.diagnostics()
    );
    server.stop(&world);

    let saved = world.saved_text();
    assert!(!saved.contains("launch_env"), "{saved}");
    assert!(
        !saved.contains(INHERITED_VALUE),
        "an inherited value reached the file: {saved}"
    );

    let server = world.start();
    assert_eq!(
        world.env_seen_by("p2"),
        "ANSWER mark=[] other=[]",
        "{}",
        world.diagnostics()
    );
    server.stop(&world);
}

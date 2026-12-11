//! `herdr server start`, end to end with the real binary: it starts the session's server in the background when none answers,
//! waits until the server answers, and exits 0; with a server already answering it starts nothing and exits 0; any failure is
//! exit 1 with one plain line on stderr.
//!
//! The server is started by the command itself and ends up detached, so the test does not hold it as a child. It finds the
//! server by its runtime dir (`support::herdr_server_pids_for_runtime_dir`), registers it with the test cleanup, and stops it
//! through the API at the end of every flow, asserting that it is gone.
#![cfg(unix)]

pub mod support;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WAIT: Duration = Duration::from_secs(30);

/// Longer than the command's own wait for the server (15 s), so a slow start is reported by the command and not by this test.
const START_LIMIT: Duration = Duration::from_secs(45);

/// Where the command is pointed at a server, the three ways an operator does it.
enum Target {
    /// `HERDR_SOCKET_PATH`: the way every other test in this repository names its sandbox server.
    Socket(PathBuf),
    /// `herdr --session NAME server start`.
    SessionFlag(&'static str),
    /// `HERDR_SESSION=NAME herdr server start`.
    SessionEnv(&'static str),
}

/// What one run of the command leaves behind.
#[derive(Debug)]
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// One test's world: a config home, a runtime dir and a home of its own. The base folder is short on purpose: every socket under
/// it must stay inside the kernel's 104-byte limit.
struct World {
    base: PathBuf,
    config_home: PathBuf,
    runtime_dir: PathBuf,
    data_dir: PathBuf,
}

impl World {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let base = PathBuf::from(format!("/tmp/hsst-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let base = fs::canonicalize(base).unwrap();
        let config_home = base.join("c");
        let runtime_dir = base.join("r");
        let data_dir = config_home.join(if cfg!(debug_assertions) {
            "herdr-dev"
        } else {
            "herdr"
        });
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(base.join("home")).unwrap();
        support::register_runtime_dir(&runtime_dir);
        // The server seeds a workspace in the folder the command ran in: a plain sh keeps its pane out of anyone's profile.
        fs::write(
            data_dir.join("config.toml"),
            "onboarding = false\n[terminal]\ndefault_shell = \"/bin/sh\"\nshell_mode = \"non_login\"\n",
        )
        .unwrap();
        Self {
            base,
            config_home,
            runtime_dir,
            data_dir,
        }
    }

    fn default_socket(&self) -> PathBuf {
        self.runtime_dir.join("herdr.sock")
    }

    /// The JSON API socket of the server `target` names.
    fn socket(&self, target: &Target) -> PathBuf {
        match target {
            Target::Socket(path) => path.clone(),
            Target::SessionFlag(name) | Target::SessionEnv(name) => {
                self.data_dir.join("sessions").join(name).join("herdr.sock")
            }
        }
    }

    /// Runs the herdr binary with every inherited `HERDR_*` removed (a pane of the operator's exports his live server's socket)
    /// and only this world's folders, and waits for it to end.
    fn run(&self, target: &Target, args: &[&str]) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_herdr"));
        support::sanitize_herdr_env_command(&mut command);
        command
            .env("HOME", self.base.join("home"))
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_RUNTIME_DIR", &self.runtime_dir)
            .current_dir(&self.base)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match target {
            Target::Socket(path) => {
                command.env("HERDR_SOCKET_PATH", path).args(args);
            }
            Target::SessionFlag(name) => {
                command.args(["--session", name]).args(args);
            }
            Target::SessionEnv(name) => {
                command.env("HERDR_SESSION", name).args(args);
            }
        }
        let mut child = command.spawn().unwrap();
        let deadline = Instant::now() + START_LIMIT;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "`herdr {}` did not end within {START_LIMIT:?}",
                    args.join(" ")
                );
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        // The command's output is small and the server it starts has no access to these pipes, so reading after the end is safe.
        let mut stdout = String::new();
        let mut stderr = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut stdout)
            .unwrap();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        Run {
            code: status.code(),
            stdout,
            stderr,
        }
    }

    /// The pids of the herdr server processes of this world's runtime dir. A server of the same build that ends while the scan
    /// reads its environment makes the scan fail, so a failed scan is retried.
    fn server_pids(&self) -> Vec<u32> {
        let mut last = None;
        for _ in 0..20 {
            match support::herdr_server_pids_for_runtime_dir(&self.runtime_dir) {
                Ok(pids) => return pids,
                Err(err) => last = Some(err),
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the scan for servers kept failing: {last:?}");
    }

    /// The servers now running, handed to the test cleanup too, so that a failed assertion cannot leave one behind.
    fn adopt_servers(&self) -> Vec<u32> {
        let pids = self.server_pids();
        for pid in &pids {
            support::register_spawned_herdr_pid(Some(*pid));
        }
        pids
    }

    fn answers(socket: &Path) -> bool {
        socket.exists() && UnixStream::connect(socket).is_ok()
    }

    fn api(&self, socket: &Path, method: &str, params: serde_json::Value) -> serde_json::Value {
        let mut stream = UnixStream::connect(socket).unwrap();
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

    /// `server.stop` through the API, then waits until no server process of this world is left and the socket no longer answers.
    fn stop(&self, target: &Target) {
        let socket = self.socket(target);
        let stopped = self.api(&socket, "server.stop", serde_json::json!({}));
        assert!(stopped.get("error").is_none(), "{stopped}");
        let deadline = Instant::now() + WAIT;
        while !self.server_pids().is_empty() || Self::answers(&socket) {
            assert!(
                Instant::now() < deadline,
                "the server did not stop: pids {:?}, socket answers {}",
                self.server_pids(),
                Self::answers(&socket)
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// The control every flow starts with: nothing runs and nothing answers, so that a later answer comes from the command.
    fn assert_no_server(&self, target: &Target) {
        assert!(self.server_pids().is_empty(), "a server is already running");
        assert!(
            !Self::answers(&self.socket(target)),
            "a socket already answers"
        );
    }

    fn assert_pane_list_answers(&self, target: &Target) {
        let panes = self.api(&self.socket(target), "pane.list", serde_json::json!({}));
        assert!(panes["result"]["panes"].is_array(), "{panes}");
    }
}

impl Drop for World {
    fn drop(&mut self) {
        support::cleanup_test_base(&self.base);
    }
}

/// No server: the command starts one, returns once it answers, and says nothing.
#[test]
fn start_without_a_server_starts_one_in_the_background_and_exits_0() {
    let world = World::new();
    let target = Target::Socket(world.default_socket());
    world.assert_no_server(&target);

    let run = world.run(&target, &["server", "start"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(run.stdout, "", "{run:?}");
    assert_eq!(run.stderr, "", "{run:?}");

    // The command is gone, and a server it started is serving.
    let pids = world.adopt_servers();
    assert!(!pids.is_empty(), "no server process after the command");
    world.assert_pane_list_answers(&target);
    world.stop(&target);
}

/// A second start finds the server and starts nothing: the same process still serves.
#[test]
fn a_second_start_exits_0_and_the_same_server_keeps_serving() {
    let world = World::new();
    let target = Target::Socket(world.default_socket());
    world.assert_no_server(&target);

    let first = world.run(&target, &["server", "start"]);
    assert_eq!(first.code, Some(0), "{first:?}");
    let pids = world.adopt_servers();
    assert!(!pids.is_empty(), "no server process after the first start");

    let second = world.run(&target, &["server", "start"]);
    assert_eq!(second.code, Some(0), "{second:?}");
    assert_eq!(second.stderr, "", "{second:?}");
    assert_eq!(
        world.server_pids(),
        pids,
        "a second start changed the set of server processes"
    );
    world.assert_pane_list_answers(&target);
    world.stop(&target);
}

/// A named session has its own server, at its own sockets, and the default session's sockets stay unanswered.
fn a_named_session_gets_its_own_server(target: Target) {
    let world = World::new();
    world.assert_no_server(&target);

    let run = world.run(&target, &["server", "start"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(run.stderr, "", "{run:?}");

    let pids = world.adopt_servers();
    assert!(!pids.is_empty(), "no server process after the command");
    world.assert_pane_list_answers(&target);
    // It is the named session's server: nothing answers at the default session's sockets.
    for default in [world.default_socket(), world.data_dir.join("herdr.sock")] {
        assert!(
            !World::answers(&default),
            "the default session answers at {}",
            default.display()
        );
    }
    world.stop(&target);
}

#[test]
fn start_with_the_session_flag_starts_that_sessions_server() {
    a_named_session_gets_its_own_server(Target::SessionFlag("login"));
}

#[test]
fn start_with_herdr_session_starts_that_sessions_server() {
    a_named_session_gets_its_own_server(Target::SessionEnv("login"));
}

/// A server that cannot come up is a failed start: exit 1, one plain line on stderr, nothing on stdout, nothing left running.
/// The socket is longer than the kernel's 104-byte limit, so the server it starts cannot bind it and ends. The command waits
/// out its 15 seconds for an answer that never comes.
#[test]
fn a_start_that_fails_exits_1_with_one_plain_line() {
    let world = World::new();
    let target = Target::Socket(world.runtime_dir.join("x".repeat(110)).join("herdr.sock"));
    world.assert_no_server(&target);

    let run = world.run(&target, &["server", "start"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(run.stdout, "", "{run:?}");
    let lines: Vec<&str> = run.stderr.lines().collect();
    assert_eq!(lines.len(), 1, "{run:?}");
    assert!(!lines[0].trim().is_empty(), "{run:?}");

    world.adopt_servers();
    let deadline = Instant::now() + WAIT;
    while !world.server_pids().is_empty() {
        assert!(Instant::now() < deadline, "a server is still running");
        std::thread::sleep(Duration::from_millis(25));
    }
}

//! `[session] resume_command_leading_space`, end to end with a real server and a real zsh set up like oh-my-zsh sets up the
//! user's history (`hist_ignore_space`, a shared history file): a restart resumes a fake agent in a pane by typing the
//! resume command into the shell, and the shell's history file shows whether that line was recorded.
//!
//! Every flow runs the same restart and differs in two things only: the setting, and how the fake agent ends. The control (the
//! setting off) must find the resume line in the history file, or an empty history proves nothing about the setting on.
#![cfg(unix)]

pub mod support;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WAIT: Duration = Duration::from_secs(30);

/// The zsh the pane runs. The test needs a real zsh: without one it cannot say anything about zsh's history, so it fails.
fn zsh_path() -> String {
    for candidate in [
        "/usr/bin/zsh",
        "/bin/zsh",
        "/usr/local/bin/zsh",
        "/opt/homebrew/bin/zsh",
    ] {
        if fs::metadata(candidate).is_ok() {
            return candidate.to_string();
        }
    }
    panic!("no zsh found: this test needs a real zsh to read its history");
}

/// The history settings oh-my-zsh's lib/history.zsh gives a user's zsh, copied as they are, and a file that records the
/// shell's pid so the test knows when it has ended.
fn zshrc(base: &std::path::Path) -> String {
    format!(
        "HISTFILE='{history}'\nHISTSIZE=50000\nSAVEHIST=10000\nsetopt extended_history hist_expire_dups_first hist_ignore_dups hist_ignore_space hist_verify share_history\nprint -r -- $$ > '{pid}'\nPROMPT='%% '\n",
        history = base.join("zsh_history").display(),
        pid = base.join("shell.pid").display(),
    )
}

/// One test's world: a config home, a runtime dir, a session saved by an earlier "run" with one pane whose agent session is
/// `session.jsonl`, a fake agent named `pi` that the pane's shell finds first on its PATH, and a zsh whose startup files live in
/// a folder of the test (never the user's).
struct World {
    base: PathBuf,
    config_home: PathBuf,
    runtime_dir: PathBuf,
    socket: PathBuf,
    data_dir: PathBuf,
}

impl World {
    fn new(agent_body: &str, leading_space: bool) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = PathBuf::from(format!("/tmp/herdr-rlspace-{}-{nonce}", std::process::id()));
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
        fs::create_dir_all(base.join("bin")).unwrap();
        fs::create_dir_all(base.join("home")).unwrap();
        fs::create_dir_all(base.join("zdot")).unwrap();
        support::register_runtime_dir(&runtime_dir);

        fs::write(base.join("zdot/.zshrc"), zshrc(&base)).unwrap();

        let log = base.join("agent.log");
        let agent = base.join("bin/pi");
        fs::write(
            &agent,
            format!(
                "#!/bin/sh\necho \"start $$\" >> '{log}'\necho \"args $*\" >> '{log}'\n{agent_body}\n",
                log = log.display(),
            ),
        )
        .unwrap();
        fs::set_permissions(&agent, fs::Permissions::from_mode(0o755)).unwrap();

        // The exit setting is on in every flow: a clean end of the agent then ends the shell too, which is what lets the test
        // read the history file once the shell has written it for the last time.
        fs::write(
            data_dir.join("config.toml"),
            format!(
                "onboarding = false\n[terminal]\ndefault_shell = \"{zsh}\"\nshell_mode = \"non_login\"\n[session]\nstartup_per_agent_delay_ms = 0\nclose_pane_when_resumed_agent_exits = true\nresume_command_leading_space = {leading_space}\n",
                zsh = zsh_path(),
            ),
        )
        .unwrap();
        let world = Self {
            base,
            config_home,
            runtime_dir,
            socket,
            data_dir,
        };
        world.save_session();
        world
    }

    fn save_session(&self) {
        let pane = serde_json::json!({"cwd": self.base, "agent_session": {
            "source": "herdr:pi", "agent": "pi", "kind": "path",
            "value": self.base.join("session.jsonl")
        }});
        let snapshot = serde_json::json!({
            "version": 3, "active": 0, "selected": 0,
            "workspaces": [{
                "id": "w1", "custom_name": "resumed", "identity_cwd": self.base,
                "tabs": [{"layout": {"Pane": 7},
                          "panes": {"7": pane},
                          "zoomed": false, "focused": 7, "root_pane": 7}]
            }]
        });
        fs::write(self.data_dir.join("session.json"), snapshot.to_string()).unwrap();
    }

    fn agent_log(&self) -> String {
        fs::read_to_string(self.base.join("agent.log")).unwrap_or_default()
    }

    fn agent_starts(&self) -> Vec<u32> {
        self.agent_log()
            .lines()
            .filter_map(|line| line.strip_prefix("start "))
            .filter_map(|pid| pid.parse().ok())
            .collect()
    }

    fn start(&self) -> Server {
        let path = format!(
            "{}:{}",
            self.base.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut command = Command::new(env!("CARGO_BIN_EXE_herdr"));
        for (key, _) in std::env::vars() {
            if key.starts_with("HERDR_") {
                command.env_remove(&key);
            }
        }
        let child = command
            .arg("server")
            .env("HOME", self.base.join("home"))
            .env("ZDOTDIR", self.base.join("zdot"))
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_RUNTIME_DIR", &self.runtime_dir)
            .env("HERDR_SOCKET_PATH", &self.socket)
            .env("PATH", path)
            .env_remove("HERDR_CLIENT_SOCKET_PATH")
            .env_remove("HERDR_STARTUP_CWD")
            .env_remove("HERDR_SESSION")
            .env_remove("HERDR_ENV")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        support::register_spawned_herdr_pid(Some(child.id()));
        support::wait_for_socket(&self.socket, Duration::from_secs(10));
        Server { child }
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

    fn pane_ids(&self) -> Vec<String> {
        self.api("pane.list", serde_json::json!({}))["result"]["panes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pane| pane["pane_id"].as_str().unwrap().to_string())
            .collect()
    }

    fn wait_until(&self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}; agent log: {:?}; panes: {:?}; history: {:?}",
                self.agent_log(),
                self.pane_ids(),
                self.history()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Types `text` and Enter into the pane, as a user would.
    fn type_into(&self, pane_id: &str, text: &str) {
        let sent = self.api(
            "pane.send_text",
            serde_json::json!({"pane_id": pane_id, "text": text}),
        );
        assert!(sent.get("error").is_none(), "{sent}");
        let sent = self.api(
            "pane.send_keys",
            serde_json::json!({"pane_id": pane_id, "keys": ["Enter"]}),
        );
        assert!(sent.get("error").is_none(), "{sent}");
    }

    /// The pid of the pane's zsh, which its `.zshrc` wrote when it started.
    fn shell_pid(&self) -> u32 {
        fs::read_to_string(self.base.join("shell.pid"))
            .unwrap_or_default()
            .trim()
            .parse()
            .unwrap_or_else(|_| {
                panic!(
                    "the pane's zsh never wrote its pid: its .zshrc did not run; agent log: {:?}",
                    self.agent_log()
                )
            })
    }

    fn wait_for_the_shell_to_end(&self) {
        let pid = self.shell_pid();
        let deadline = Instant::now() + WAIT;
        while !process_is_gone(pid) {
            assert!(
                Instant::now() < deadline,
                "the pane's zsh (pid {pid}) did not end; history: {:?}",
                self.history()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// The commands in the shell's history file, oldest first (none while the file does not exist). `extended_history` writes
    /// each as `: <time>:<seconds>;<command>`.
    fn history(&self) -> Vec<String> {
        let bytes = fs::read(self.base.join("zsh_history")).unwrap_or_default();
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(|line| match line.strip_prefix(": ") {
                Some(rest) => rest.split_once(';').map_or(rest, |(_, cmd)| cmd),
                None => line,
            })
            .map(str::to_string)
            .collect()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        support::cleanup_test_base(&self.base);
    }
}

struct Server {
    child: Child,
}

impl Server {
    /// `herdr server stop` through the API, then waits for the process to end.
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
}

impl Drop for Server {
    fn drop(&mut self) {
        let pid = self.child.id();
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            support::unregister_spawned_herdr_pid(Some(pid));
            return;
        }
        // SIGTERM asks the server to stop; the kill is the last resort.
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

/// True when no live process has this pid (a zombie that nobody has reaped yet counts as gone).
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

/// What a flow leaves behind.
struct Outcome {
    /// How many times the fake agent ran: the proof that the resume command was typed and executed.
    agent_runs: usize,
    /// The arguments the fake agent got, one string per run.
    agent_args: Vec<String>,
    /// The shell's history once the flow's last command has run.
    history: Vec<String>,
    /// The history once the pane's shell has ended and written it for the last time.
    history_at_the_end: Vec<String>,
}

/// One restart that resumes the fake agent in a zsh pane.
///
/// - `ends_cleanly`: the agent exits 0, so the shell (told `&& exit`) ends with it and the pane closes. Otherwise the agent
///   exits 1, the shell stays, and the test types an ordinary command into it, which a user would record in his history.
fn run_flow(leading_space: bool, ends_cleanly: bool) -> (Outcome, String) {
    let world = World::new(
        if ends_cleanly { "exit 0" } else { "exit 1" },
        leading_space,
    );
    let probe = world.base.join("PROBE");
    let probe_command = format!("touch '{}'", probe.display());
    let server = world.start();
    world.wait_until("the agent to be resumed", |w| w.agent_starts().len() == 1);

    let history = if ends_cleanly {
        world.wait_until("the pane to close", |w| w.pane_ids().is_empty());
        world.wait_for_the_shell_to_end();
        let history = world.history();
        server.stop(&world);
        history
    } else {
        // The agent has ended (it exits at once); the shell stays and answers: an ordinary command typed into it runs.
        let agent_pid = world.agent_starts()[0];
        world.wait_until("the agent to end", |_| process_is_gone(agent_pid));
        let panes = world.pane_ids();
        assert_eq!(panes.len(), 1, "the pane must stay after a failing agent");
        world.type_into(&panes[0], &probe_command);
        world.wait_until("the shell to run the typed command", |_| probe.exists());
        // The history file is appended as each command is entered; wait for the typed command's line, which comes after
        // anything the resume line would have written.
        world.wait_until("the typed command in the history", |w| {
            w.history().iter().any(|line| line == &probe_command)
        });
        let history = world.history();
        server.stop(&world);
        world.wait_for_the_shell_to_end();
        history
    };
    let outcome = Outcome {
        agent_runs: world.agent_starts().len(),
        agent_args: world
            .agent_log()
            .lines()
            .filter_map(|line| line.strip_prefix("args "))
            .map(str::to_string)
            .collect(),
        history,
        history_at_the_end: world.history(),
    };
    (outcome, probe_command)
}

fn recorded_the_resume_line(history: &[String]) -> bool {
    history.iter().any(|line| line.contains("--session"))
}

/// The agent runs, ends 0 and the shell exits with it. With the setting on the resume line is not in the history.
#[test]
fn a_resume_line_typed_with_a_leading_space_is_not_recorded_when_the_agent_ends_cleanly() {
    let (outcome, _) = run_flow(true, true);
    // The agent really ran from the typed line, or an empty history would prove nothing.
    assert_eq!(outcome.agent_runs, 1);
    assert!(
        outcome.agent_args[0].starts_with("--session "),
        "{:?}",
        outcome.agent_args
    );
    assert!(
        !recorded_the_resume_line(&outcome.history_at_the_end),
        "the resume line was recorded in the history: {:?}",
        outcome.history_at_the_end
    );
    assert_eq!(
        outcome.history_at_the_end,
        Vec::<String>::new(),
        "the history gained a line"
    );
}

/// The agent ends non-zero and the shell stays. The user then types a command: with the setting on the history gains that one
/// line and not the resume line, neither at once nor once the shell has ended.
#[test]
fn a_resume_line_typed_with_a_leading_space_is_not_recorded_when_a_command_is_typed_after_it() {
    let (outcome, probe_command) = run_flow(true, false);
    assert_eq!(outcome.agent_runs, 1);
    assert!(
        outcome.agent_args[0].starts_with("--session "),
        "{:?}",
        outcome.agent_args
    );
    assert_eq!(
        outcome.history,
        vec![probe_command.clone()],
        "the history should gain the typed command only"
    );
    assert_eq!(
        outcome.history_at_the_end,
        vec![probe_command],
        "the history changed when the shell ended"
    );
}

/// The control: with the setting off the same restart DOES record the resume line. This is what makes the two tests above able to
/// fail: a zsh whose history could not be read, or whose options differ from a user's, would show an empty history in all
/// of them.
#[test]
fn control_without_the_setting_the_resume_line_is_recorded() {
    let (clean, _) = run_flow(false, true);
    assert_eq!(clean.agent_runs, 1);
    assert_eq!(
        clean.history_at_the_end.len(),
        1,
        "the resume line should be the history's only line: {:?}",
        clean.history_at_the_end
    );
    assert!(
        recorded_the_resume_line(&clean.history_at_the_end),
        "{:?}",
        clean.history_at_the_end
    );
}

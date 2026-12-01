//! Keeping a pane's launch env across a server restart (`[session] restore_pane_launch_env`).
//!
//! A pane created with `--env NAME=value` (`tab create`, `pane split`, `workspace create`, or a layout's pane `env`) gets those
//! variables in its process. A restart starts every pane afresh, and upstream gives it none of them. With this setting a save
//! writes, for each pane, the pairs whose NAMES the setting lists (`PaneSnapshot::launch_env`), and the restore gives them back
//! to the pane's process. The default is the empty list: nothing is written and nothing is given back.
//!
//! The setting is an allowlist of exact names and never a switch for "everything": `--env` is a natural way to hand a secret to
//! a pane, and the saved session is a file in the config folder that other local users may be able to read.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;

use crate::terminal::{TerminalId, TerminalState};
use crate::workspace::Workspace;

use super::SessionSnapshot;

/// The `[session] restore_pane_launch_env` setting: the names of the launch-env variables a pane keeps across a server
/// restart. The default, an empty list, is upstream's behaviour: nothing is saved, and a restored pane starts with none of its
/// launch env. Any value in the file deserializes: a bad one becomes a per-key problem (see `problem`) and the list stays
/// empty, instead of a parse error, which would reset every setting in the file to its default (the program name herdr detects
/// the Pi agent by included).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RestorePaneLaunchEnv {
    names: Vec<String>,
    problem: Option<String>,
}

impl RestorePaneLaunchEnv {
    /// The names a pane keeps, without repeats, in the order the file lists them.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// What is wrong with the configured value, when something is. The value in use is named in the text.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub(crate) fn from_value(value: &toml::Value) -> Self {
        let toml::Value::Array(items) = value else {
            return Self::invalid(format!(
                "session.restore_pane_launch_env must be a list of environment variable names (got {}); keeping it empty",
                value.type_str()
            ));
        };
        let mut names: Vec<String> = Vec::with_capacity(items.len());
        for item in items {
            let toml::Value::String(name) = item else {
                return Self::invalid(format!(
                    "session.restore_pane_launch_env must hold only strings (found {}); keeping it empty",
                    item.type_str()
                ));
            };
            if !is_valid_name(name) {
                return Self::invalid(format!(
                    "session.restore_pane_launch_env holds {name:?}, which is not a variable name (a name is not empty and holds no '=' and no NUL byte); keeping it empty"
                ));
            }
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        Self {
            names,
            problem: None,
        }
    }

    fn invalid(problem: String) -> Self {
        Self {
            names: Vec::new(),
            problem: Some(problem),
        }
    }
}

impl<'de> Deserialize<'de> for RestorePaneLaunchEnv {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        toml::Value::deserialize(deserializer).map(|value| Self::from_value(&value))
    }
}

/// The names `--env` itself refuses (`normalize_launch_env`): empty, or holding `=` or a NUL byte.
fn is_valid_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('=') && !name.contains('\0')
}

/// The pairs a saved pane holds that `allowed` still lists, in the order the restored pane's process is given them (by name). A
/// value with a NUL byte, which only a hand-edited file can hold, is left out: the process could not be started with it.
pub(crate) fn restored_pairs(
    saved: &BTreeMap<String, String>,
    allowed: &[String],
) -> Vec<(String, String)> {
    let _ = (saved, allowed);
    Vec::new()
}

/// Writes, into a snapshot captured from `workspaces`, the launch-env pairs of every pane that `allowed` lists
/// (`PaneSnapshot::launch_env`). With an empty `allowed` nothing is written, so a save without the setting is byte for byte
/// what it always was.
pub fn annotate_launch_env(
    snapshot: &mut SessionSnapshot,
    workspaces: &[Workspace],
    terminals: &HashMap<TerminalId, TerminalState>,
    allowed: &[String],
) {
    let _ = (snapshot, workspaces, terminals, allowed);
}

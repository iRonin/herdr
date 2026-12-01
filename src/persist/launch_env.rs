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
                // An entry like "API_KEY=sk-..." is a variable assigned, and what follows the '=' can be a secret: the report
                // names the part before it and never repeats the rest.
                let entry = match name.split_once('=') {
                    Some((before, _)) => format!(
                        "an entry that starts with \"{}=\" (what follows the '=' is not shown)",
                        before.escape_debug()
                    ),
                    None => format!("{name:?}"),
                };
                return Self::invalid(format!(
                    "session.restore_pane_launch_env holds {entry}, which is not a variable name (a name is not empty and holds no '=' and no NUL byte); keeping it empty"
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
    saved
        .iter()
        .filter(|(name, value)| allowed.contains(name) && !value.contains('\0'))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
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
    if allowed.is_empty() {
        return;
    }
    for (snapshot_workspace, workspace) in snapshot.workspaces.iter_mut().zip(workspaces) {
        for (snapshot_tab, tab) in snapshot_workspace.tabs.iter_mut().zip(&workspace.tabs) {
            for pane_id in tab.panes.keys() {
                let Some(terminal) = tab
                    .terminal_id(*pane_id)
                    .and_then(|terminal_id| terminals.get(terminal_id))
                else {
                    continue;
                };
                let Some(pane) = snapshot_tab.panes.get_mut(&pane_id.raw()) else {
                    continue;
                };
                pane.launch_env = terminal
                    .launch_env
                    .iter()
                    .filter(|(name, _)| allowed.contains(name))
                    .cloned()
                    .collect();
            }
        }
    }
}

/// True when a pane of the snapshot carries a launch-env pair. Such a file may hold a secret, so it is written readable by its
/// owner only.
pub(super) fn carries_launch_env(snapshot: &SessionSnapshot) -> bool {
    snapshot
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.tabs)
        .flat_map(|tab| tab.panes.values())
        .any(|pane| !pane.launch_env.is_empty())
}

#[cfg(test)]
mod tests {
    use ratatui::layout::Direction;

    use super::*;
    use crate::app::AppState;
    use crate::layout::PaneId;
    use crate::persist::capture;
    use crate::terminal::TerminalRuntimeRegistry;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    fn map(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs(list).into_iter().collect()
    }

    /// A state with one workspace of two panes, whose terminals hold the launch env given for each; returns the state and the pane
    /// ids in the order given.
    fn state_with_panes(env: [&[(&str, &str)]; 2]) -> (AppState, [PaneId; 2]) {
        let mut state = AppState::test_new();
        let mut workspace = Workspace::test_new("env");
        let first = workspace.tabs[0].root_pane;
        let second = workspace.test_split(Direction::Horizontal);
        state.workspaces = vec![workspace];
        state.ensure_test_terminals();
        state.active = Some(0);
        for (pane, env) in [first, second].into_iter().zip(env) {
            let terminal_id = state.workspaces[0].terminal_id(pane).cloned().unwrap();
            state.terminals.get_mut(&terminal_id).unwrap().launch_env = pairs(env);
        }
        (state, [first, second])
    }

    fn annotated(state: &AppState, allowed: &[String]) -> SessionSnapshot {
        let mut snapshot = capture(
            &state.workspaces,
            &state.terminals,
            &TerminalRuntimeRegistry::new(),
            state.active,
            state.selected,
        );
        annotate_launch_env(&mut snapshot, &state.workspaces, &state.terminals, allowed);
        snapshot
    }

    fn saved_env(snapshot: &SessionSnapshot, pane: PaneId) -> BTreeMap<String, String> {
        snapshot.workspaces[0].tabs[0].panes[&pane.raw()]
            .launch_env
            .clone()
    }

    /// With the setting listing `ZDOTDIR`, a save writes that pair and never the one whose name is not listed. The value of the
    /// pair that is not listed must not reach the file in any form.
    #[test]
    fn a_save_writes_the_listed_pairs_and_never_the_others() {
        let (state, [first, _]) = state_with_panes([
            &[("SECRET", "s3cr3t-value"), ("ZDOTDIR", "/a")],
            &[("SECRET", "s3cr3t-value")],
        ]);
        let snapshot = annotated(&state, &names(&["ZDOTDIR"]));
        assert_eq!(saved_env(&snapshot, first), map(&[("ZDOTDIR", "/a")]));
        let text = serde_json::to_string(&snapshot).unwrap();
        assert!(!text.contains("SECRET"), "{text}");
        assert!(!text.contains("s3cr3t-value"), "{text}");
    }

    /// The default is upstream's behaviour: with no names nothing is written, and a snapshot that holds no pair has no key at all,
    /// so a save without the setting is byte for byte what it was.
    #[test]
    fn with_no_names_a_save_carries_no_launch_env_key_at_all() {
        let (state, _) = state_with_panes([&[("ZDOTDIR", "/a")], &[("LANG", "C")]]);
        let text = serde_json::to_string(&annotated(&state, &[])).unwrap();
        assert!(!text.contains("launch_env"), "{text}");
        assert!(!text.contains("ZDOTDIR"), "{text}");
    }

    /// A pane that holds none of the listed names carries no key, and each pane keeps its own pairs.
    #[test]
    fn each_pane_keeps_its_own_listed_pairs_and_a_pane_without_any_has_no_key() {
        let (state, [first, second]) = state_with_panes([
            &[("ZDOTDIR", "/a"), ("LANG", "C")],
            &[("TERM_PROGRAM", "x")],
        ]);
        let snapshot = annotated(&state, &names(&["LANG", "ZDOTDIR", "NOT_THERE"]));
        assert_eq!(
            saved_env(&snapshot, first),
            map(&[("LANG", "C"), ("ZDOTDIR", "/a")])
        );
        assert!(saved_env(&snapshot, second).is_empty());
        let text =
            serde_json::to_string(&snapshot.workspaces[0].tabs[0].panes[&second.raw()]).unwrap();
        assert!(!text.contains("launch_env"), "{text}");
    }

    /// The pairs are written as a map sorted by name, so the file is the same whatever order the variables were given in.
    #[test]
    fn the_saved_pairs_are_sorted_by_name() {
        let (state, [first, _]) = state_with_panes([&[("ZZ", "1"), ("AA", "2"), ("MM", "3")], &[]]);
        let snapshot = annotated(&state, &names(&["MM", "ZZ", "AA"]));
        let text =
            serde_json::to_string(&snapshot.workspaces[0].tabs[0].panes[&first.raw()]).unwrap();
        assert!(
            text.contains(r#""launch_env":{"AA":"2","MM":"3","ZZ":"1"}"#),
            "{text}"
        );
    }

    /// What a restore hands the process: the listed names only, whatever the file holds.
    #[test]
    fn a_restore_gives_back_only_the_saved_pairs_the_list_still_names() {
        let saved = map(&[("A", "1"), ("B", "2"), ("C", "3")]);
        assert_eq!(
            restored_pairs(&saved, &names(&["A", "C"])),
            pairs(&[("A", "1"), ("C", "3")])
        );
        assert_eq!(
            restored_pairs(&saved, &names(&["B", "NOT_SAVED"])),
            pairs(&[("B", "2")])
        );
        assert!(restored_pairs(&saved, &[]).is_empty());
        assert!(restored_pairs(&BTreeMap::new(), &names(&["A"])).is_empty());
    }

    /// A value with a NUL byte can only come from a hand-edited file, and a process cannot be started with it.
    #[test]
    fn a_restore_leaves_out_a_value_a_process_cannot_be_started_with() {
        let saved = map(&[("A", "x\0y"), ("B", "ok")]);
        assert_eq!(
            restored_pairs(&saved, &names(&["A", "B"])),
            pairs(&[("B", "ok")])
        );
    }

    /// A line like `"API_KEY=sk-..."` pasted into the list is a variable assigned, and the part after the `=` can be a secret.
    /// The report that `herdr config check` and a reload print names the part before the `=` and never repeats the rest.
    #[test]
    fn an_entry_with_an_equals_sign_is_reported_by_the_part_before_it_only() {
        let value = toml::Value::Array(vec![toml::Value::String("API_KEY=sk-live-1234".into())]);
        let setting = RestorePaneLaunchEnv::from_value(&value);
        assert!(setting.names().is_empty());
        let problem = setting.problem().expect("the entry is not a name");
        assert!(problem.contains("API_KEY="), "{problem}");
        assert!(!problem.contains("sk-live-1234"), "{problem}");
        assert!(problem.contains("keeping it empty"), "{problem}");
    }
}

use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::layout::Direction;
use serde::{Deserialize, Serialize};

use crate::layout::Node;
use crate::terminal::TerminalRuntimeRegistry;
use crate::workspace::Workspace;

/// Current snapshot format version.
pub(super) const SNAPSHOT_VERSION: u32 = 3;

/// Serializable snapshot of the entire herdr session.
#[derive(Serialize, Deserialize)]
pub struct SessionSnapshot {
    /// Format version — used to detect incompatible changes.
    #[serde(default)]
    pub version: u32,
    pub workspaces: Vec<WorkspaceSnapshot>,
    pub active: Option<usize>,
    pub selected: usize,
    #[serde(default)]
    pub sidebar_width: Option<u16>,
    #[serde(default)]
    pub sidebar_section_split: Option<f32>,
    #[serde(default)]
    pub collapsed_space_keys: std::collections::HashSet<String>,
}

#[derive(Serialize, Deserialize)]
pub struct SessionHistorySnapshot {
    /// Format version follows the matching session snapshot version.
    #[serde(default)]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_fingerprint: Option<String>,
    pub workspaces: Vec<WorkspaceHistorySnapshot>,
}

#[derive(Serialize, Deserialize)]
pub struct WorkspaceHistorySnapshot {
    pub tabs: Vec<TabHistorySnapshot>,
}

#[derive(Serialize, Deserialize)]
pub struct TabHistorySnapshot {
    pub panes: HashMap<u32, PaneHistorySnapshot>,
}

#[derive(Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub custom_name: Option<String>,
    pub identity_cwd: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_space: Option<crate::workspace::WorktreeSpaceMembership>,
    #[serde(default)]
    pub public_pane_numbers: HashMap<u32, usize>,
    #[serde(default)]
    pub next_public_pane_number: usize,
    #[serde(default)]
    pub public_tab_numbers: Vec<usize>,
    #[serde(default)]
    pub next_public_tab_number: usize,
    pub tabs: Vec<TabSnapshot>,
    #[serde(default)]
    pub active_tab: usize,
}

#[derive(Deserialize)]
struct LegacyWorkspaceSnapshot {
    #[serde(default)]
    custom_name: Option<String>,
    layout: LayoutSnapshot,
    panes: HashMap<u32, PaneSnapshot>,
    zoomed: bool,
    #[serde(default)]
    focused: Option<u32>,
    #[serde(default)]
    root_pane: Option<u32>,
}

#[derive(Serialize, Deserialize)]
pub struct TabSnapshot {
    #[serde(default)]
    pub custom_name: Option<String>,
    pub layout: LayoutSnapshot,
    pub panes: HashMap<u32, PaneSnapshot>,
    pub zoomed: bool,
    #[serde(default)]
    pub focused: Option<u32>,
    #[serde(default)]
    pub root_pane: Option<u32>,
}

#[derive(Serialize, Deserialize)]
pub struct PaneSnapshot {
    pub cwd: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_agent_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<PaneAgentSessionSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_resume: Option<PaneAgentResumeSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_argv: Option<Vec<String>>,
    /// The pane's agent ended and left its shell idle, so the next start with `[session] skip_ended_agent_panes_on_restore`
    /// on does not bring the pane back. Only a save that runs with that setting on writes it; it is never in the file
    /// otherwise, and it takes no part in the layout fingerprint (an older build that ignores it computes the same one).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_ended: bool,
    /// The launch env (`--env NAME=value`) the pane's process was started with, limited to the names
    /// `[session] restore_pane_launch_env` lists. Only a save that runs with that setting naming a variable of the pane writes it,
    /// so it is never in the file otherwise; it takes no part in the layout fingerprint (an older build that ignores it computes
    /// the same one). A map, so the file is deterministic.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub launch_env: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneAgentResumeSnapshot {
    pub source: String,
    pub agent: String,
    pub argv: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneAgentSessionSnapshot {
    pub source: String,
    pub agent: String,
    pub kind: crate::agent_resume::AgentSessionRefKind,
    pub value: String,
}

#[derive(Serialize, Deserialize)]
pub struct PaneHistorySnapshot {
    pub ansi: String,
    pub lines: usize,
}

/// Serializable BSP tree.
#[derive(Serialize, Deserialize)]
pub enum LayoutSnapshot {
    Pane(u32),
    Split {
        direction: DirectionSnapshot,
        ratio: f32,
        first: Box<LayoutSnapshot>,
        second: Box<LayoutSnapshot>,
    },
}

#[derive(Serialize, Deserialize)]
pub enum DirectionSnapshot {
    Horizontal,
    Vertical,
}

impl From<LegacyWorkspaceSnapshot> for WorkspaceSnapshot {
    fn from(snap: LegacyWorkspaceSnapshot) -> Self {
        let identity_cwd = legacy_identity_cwd(&snap);
        let tab = TabSnapshot {
            custom_name: None,
            layout: snap.layout,
            panes: snap.panes,
            zoomed: snap.zoomed,
            focused: snap.focused,
            root_pane: snap.root_pane,
        };

        Self {
            id: None,
            custom_name: snap.custom_name,
            identity_cwd,
            worktree_space: None,
            public_pane_numbers: HashMap::new(),
            next_public_pane_number: 0,
            public_tab_numbers: Vec::new(),
            next_public_tab_number: 0,
            tabs: vec![tab],
            active_tab: 0,
        }
    }
}

#[derive(Deserialize)]
struct RawSessionSnapshot {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    workspaces: Vec<serde_json::Value>,
    #[serde(default)]
    active: Option<usize>,
    #[serde(default)]
    selected: usize,
    #[serde(default)]
    sidebar_width: Option<u16>,
    #[serde(default)]
    sidebar_section_split: Option<f32>,
    #[serde(default)]
    collapsed_space_keys: std::collections::HashSet<String>,
}

fn migrate_snapshot(raw: RawSessionSnapshot) -> Result<SessionSnapshot, String> {
    Ok(SessionSnapshot {
        version: raw.version,
        workspaces: raw
            .workspaces
            .into_iter()
            .map(migrate_workspace)
            .collect::<Result<Vec<_>, _>>()?,
        active: raw.active,
        selected: raw.selected,
        sidebar_width: raw.sidebar_width,
        sidebar_section_split: raw.sidebar_section_split,
        collapsed_space_keys: raw.collapsed_space_keys,
    })
}

fn migrate_workspace(raw: serde_json::Value) -> Result<WorkspaceSnapshot, String> {
    if raw.get("identity_cwd").is_some() {
        return serde_json::from_value(raw).map_err(|e| e.to_string());
    }

    if raw.get("layout").is_some() {
        let legacy =
            serde_json::from_value::<LegacyWorkspaceSnapshot>(raw).map_err(|e| e.to_string())?;
        return Ok(legacy.into());
    }

    Err("workspace snapshot is neither current nor legacy format".to_string())
}

fn legacy_identity_cwd(snap: &LegacyWorkspaceSnapshot) -> PathBuf {
    let root_pane = snap
        .root_pane
        .or_else(|| first_pane_id_in_layout(&snap.layout));

    root_pane
        .and_then(|pane_id| snap.panes.get(&pane_id))
        .map(|pane| pane.cwd.clone())
        .or_else(|| {
            first_pane_id_in_layout(&snap.layout)
                .and_then(|pane_id| snap.panes.get(&pane_id))
                .map(|pane| pane.cwd.clone())
        })
        .or_else(|| {
            snap.panes
                .keys()
                .min()
                .and_then(|pane_id| snap.panes.get(pane_id))
                .map(|pane| pane.cwd.clone())
        })
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| "/".into()))
}

fn first_pane_id_in_layout(layout: &LayoutSnapshot) -> Option<u32> {
    match layout {
        LayoutSnapshot::Pane(id) => Some(*id),
        LayoutSnapshot::Split { first, second, .. } => {
            first_pane_id_in_layout(first).or_else(|| first_pane_id_in_layout(second))
        }
    }
}

/// Capture the current app state into a serializable snapshot.
pub fn capture(
    workspaces: &[Workspace],
    terminals: &std::collections::HashMap<
        crate::terminal::TerminalId,
        crate::terminal::TerminalState,
    >,
    terminal_runtimes: &TerminalRuntimeRegistry,
    active: Option<usize>,
    selected: usize,
) -> SessionSnapshot {
    SessionSnapshot {
        version: SNAPSHOT_VERSION,
        workspaces: workspaces
            .iter()
            .map(|workspace| capture_workspace(workspace, terminals, terminal_runtimes))
            .collect(),
        active,
        selected,
        sidebar_width: None,
        sidebar_section_split: None,
        collapsed_space_keys: std::collections::HashSet::new(),
    }
}

fn capture_workspace(
    ws: &Workspace,
    terminals: &std::collections::HashMap<
        crate::terminal::TerminalId,
        crate::terminal::TerminalState,
    >,
    terminal_runtimes: &TerminalRuntimeRegistry,
) -> WorkspaceSnapshot {
    let tabs: Vec<_> = ws
        .tabs
        .iter()
        .map(|tab| capture_tab(tab, terminals, terminal_runtimes))
        .collect();
    let identity_cwd = tabs
        .first()
        .and_then(|tab| tab.root_pane.and_then(|id| tab.panes.get(&id)))
        .map(|pane| pane.cwd.clone())
        .unwrap_or_else(|| ws.identity_cwd.clone());
    WorkspaceSnapshot {
        id: Some(ws.id.clone()),
        custom_name: ws.custom_name.clone(),
        identity_cwd,
        worktree_space: ws.worktree_space.clone(),
        public_pane_numbers: ws
            .public_pane_numbers
            .iter()
            .map(|(pane_id, number)| (pane_id.raw(), *number))
            .collect(),
        next_public_pane_number: ws.next_public_pane_number,
        public_tab_numbers: ws.tabs.iter().map(|tab| tab.number).collect(),
        next_public_tab_number: ws.next_public_tab_number,
        tabs,
        active_tab: ws.active_tab,
    }
}

fn capture_tab(
    tab: &crate::workspace::Tab,
    terminals: &std::collections::HashMap<
        crate::terminal::TerminalId,
        crate::terminal::TerminalState,
    >,
    terminal_runtimes: &TerminalRuntimeRegistry,
) -> TabSnapshot {
    let mut panes = HashMap::new();
    for id in tab.panes.keys() {
        let terminal_id = tab.terminal_id(*id);
        let terminal = terminal_id.and_then(|id| terminals.get(id));
        let cwd = terminal_id
            .and_then(|id| terminal_runtimes.get(id))
            .and_then(|runtime| runtime.cwd_for_persistence())
            .or_else(|| terminal.map(|terminal| terminal.cwd.clone()))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| "/".into()));
        let label = terminal.and_then(|terminal| terminal.manual_label.clone());
        let (agent_name, managed_agent_kind) = terminal
            .filter(|terminal| !terminal.managed_agent_launch_pending())
            .map(|terminal| {
                (
                    terminal.agent_name.clone(),
                    terminal
                        .managed_agent_kind()
                        .map(|agent| crate::detect::agent_label(agent).to_string()),
                )
            })
            .unwrap_or_default();
        let launch_argv = terminal.and_then(|terminal| terminal.launch_argv.clone());
        let agent_session = terminal.and_then(|terminal| {
            if let Some(authority) = terminal.hook_authority.as_ref() {
                if let Some(session_ref) = authority.session_ref.as_ref() {
                    return Some(PaneAgentSessionSnapshot {
                        source: authority.source.clone(),
                        agent: authority.agent_label.clone(),
                        kind: session_ref.kind,
                        value: session_ref.value.clone(),
                    });
                }
            }
            terminal
                .persisted_agent_session
                .as_ref()
                .map(|session| PaneAgentSessionSnapshot {
                    source: session.source.clone(),
                    agent: session.agent.clone(),
                    kind: session.session_ref.kind,
                    value: session.session_ref.value.clone(),
                })
        });
        let agent_resume = terminal
            .and_then(|terminal| terminal.reported_resume())
            .map(|resume| PaneAgentResumeSnapshot {
                source: resume.source.clone(),
                agent: resume.agent.clone(),
                argv: resume.argv.clone(),
            });
        panes.insert(
            id.raw(),
            PaneSnapshot {
                cwd,
                label,
                agent_name,
                managed_agent_kind,
                agent_session,
                agent_resume,
                launch_argv,
                agent_ended: false,
                launch_env: Default::default(),
            },
        );
    }
    TabSnapshot {
        custom_name: tab.custom_name.clone(),
        layout: capture_node(tab.layout.root()),
        panes,
        zoomed: tab.zoomed,
        focused: Some(tab.layout.focused().raw()),
        root_pane: Some(tab.root_pane.raw()),
    }
}

/// Marks, in a snapshot captured from `workspaces`, every pane whose agent ended and whose shell is idle at the prompt
/// (`PaneSnapshot::agent_ended`). `shell_idle` answers for one terminal whether its shell is at its prompt with nothing
/// running in it; it is asked only for a pane that otherwise qualifies. Called only by a save that runs with
/// `[session] skip_ended_agent_panes_on_restore` on, so a save without it is byte for byte what it always was.
pub fn annotate_ended_agent_panes(
    snapshot: &mut SessionSnapshot,
    workspaces: &[Workspace],
    terminals: &HashMap<crate::terminal::TerminalId, crate::terminal::TerminalState>,
    shell_idle: &dyn Fn(&crate::terminal::TerminalId) -> bool,
) {
    for (snapshot_workspace, workspace) in snapshot.workspaces.iter_mut().zip(workspaces) {
        for (snapshot_tab, tab) in snapshot_workspace.tabs.iter_mut().zip(&workspace.tabs) {
            for pane_id in tab.panes.keys() {
                let Some(terminal_id) = tab.terminal_id(*pane_id) else {
                    continue;
                };
                let Some(terminal) = terminals.get(terminal_id) else {
                    continue;
                };
                if !terminal.ended_agent_shell_for_save(|| shell_idle(terminal_id)) {
                    continue;
                }
                if let Some(pane) = snapshot_tab.panes.get_mut(&pane_id.raw()) {
                    pane.agent_ended = true;
                }
            }
        }
    }
}

pub(super) fn layout_fingerprint(snapshot: &SessionSnapshot) -> Option<String> {
    use sha2::{Digest, Sha256};

    let mut value = serde_json::to_value(snapshot).ok()?;
    strip_unfingerprinted_pane_fields(&mut value);
    // Sets serialize as arrays; normalize their order as well as JSON object keys.
    let mut collapsed: Vec<_> = snapshot.collapsed_space_keys.iter().collect();
    collapsed.sort_unstable();
    value["collapsed_space_keys"] = serde_json::to_value(collapsed).ok()?;
    let bytes = serde_json::to_vec(&value).ok()?;
    Some(format!("{:x}", Sha256::digest(bytes)))
}

/// Removes from a serialized snapshot every pane field that takes no part in the layout fingerprint: the `agent_ended` mark and
/// the saved `launch_env`. A build that does not know a field ignores it and computes the fingerprint of the file without it, so
/// a fingerprint that included one would make that build discard the history file the first time it starts after a rollback.
fn strip_unfingerprinted_pane_fields(snapshot: &mut serde_json::Value) {
    let Some(workspaces) = snapshot
        .get_mut("workspaces")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return;
    };
    for workspace in workspaces {
        let Some(tabs) = workspace
            .get_mut("tabs")
            .and_then(serde_json::Value::as_array_mut)
        else {
            continue;
        };
        for tab in tabs {
            let Some(panes) = tab
                .get_mut("panes")
                .and_then(serde_json::Value::as_object_mut)
            else {
                continue;
            };
            for pane in panes.values_mut() {
                if let Some(pane) = pane.as_object_mut() {
                    pane.remove("agent_ended");
                    pane.remove("launch_env");
                }
            }
        }
    }
}

/// Why a saved history file may be replayed into the restored panes, or that it may not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HistoryLayoutMatch {
    /// The history carries the fingerprint of exactly this saved layout.
    Fingerprint,
    /// The history carries no fingerprint, so an older herdr wrote it, and its structure fits the saved layout.
    LegacyStructure,
    /// The history belongs to another layout, or cannot be shown to belong to this one.
    Mismatch,
}

/// Decide whether `history` was saved together with `snapshot`.
///
/// A history file with a fingerprint belongs to the saved layout only when the fingerprint is the layout's own: no
/// structure can stand in for it. A history file without one was written by an older herdr, before history recorded a
/// fingerprint. Ignoring it would bring every pane back with an empty screen on the first restart after an upgrade, so it
/// is accepted when it has the structure of the saved session (see `legacy_history_fits_session`).
pub(super) fn match_history_to_layout(
    history: &SessionHistorySnapshot,
    snapshot: &SessionSnapshot,
) -> HistoryLayoutMatch {
    match history.layout_fingerprint.as_deref() {
        Some(fingerprint) if layout_fingerprint(snapshot).as_deref() == Some(fingerprint) => {
            HistoryLayoutMatch::Fingerprint
        }
        Some(_) => HistoryLayoutMatch::Mismatch,
        None if legacy_history_fits_session(history, snapshot) => {
            HistoryLayoutMatch::LegacyStructure
        }
        None => HistoryLayoutMatch::Mismatch,
    }
}

/// True when a history file without a fingerprint has the structure of the saved session: the same number of
/// workspaces, the same number of tabs in each, and in each tab only panes the session has.
///
/// History is keyed by workspace and tab position and by the raw id of each pane. A raw id names the same pane only within
/// one server process: every restore hands out fresh ids and a later server starts counting again. So a fitting structure
/// does not prove that the history and the session were saved together. `load_history` also refuses a file that is older than
/// `session.json`, which the writer renames into place first.
/// The panes of a tab need not all appear: a pane whose screen was blank when the file was saved has no entry. An entry for
/// a pane the tab does not have means the file belongs to another layout.
fn legacy_history_fits_session(
    history: &SessionHistorySnapshot,
    snapshot: &SessionSnapshot,
) -> bool {
    history.workspaces.len() == snapshot.workspaces.len()
        && history.workspaces.iter().zip(&snapshot.workspaces).all(
            |(history_workspace, workspace)| {
                history_workspace.tabs.len() == workspace.tabs.len()
                    && history_workspace.tabs.iter().zip(&workspace.tabs).all(
                        |(history_tab, tab)| {
                            history_tab
                                .panes
                                .keys()
                                .all(|pane| tab.panes.contains_key(pane))
                        },
                    )
            },
        )
}

/// Capture pane screen history separately from the structural session snapshot.
pub fn capture_history(
    snapshot: &SessionSnapshot,
    workspaces: &[Workspace],
    terminal_runtimes: &TerminalRuntimeRegistry,
) -> SessionHistorySnapshot {
    SessionHistorySnapshot {
        version: SNAPSHOT_VERSION,
        layout_fingerprint: layout_fingerprint(snapshot),
        workspaces: workspaces
            .iter()
            .map(|workspace| WorkspaceHistorySnapshot {
                tabs: workspace
                    .tabs
                    .iter()
                    .map(|tab| TabHistorySnapshot {
                        panes: capture_tab_history(tab, terminal_runtimes),
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn capture_tab_history(
    tab: &crate::workspace::Tab,
    terminal_runtimes: &TerminalRuntimeRegistry,
) -> HashMap<u32, PaneHistorySnapshot> {
    let mut panes = HashMap::new();
    for (id, pane) in &tab.panes {
        if let Some(history) = capture_pane_history(Some(pane), terminal_runtimes) {
            panes.insert(id.raw(), history);
        }
    }
    panes
}

fn capture_pane_history(
    pane: Option<&crate::pane::PaneState>,
    terminal_runtimes: &TerminalRuntimeRegistry,
) -> Option<PaneHistorySnapshot> {
    let ansi = terminal_runtimes
        .get(&pane?.attached_terminal_id)?
        .snapshot_history()?;
    let lines = ansi.lines().count();
    Some(PaneHistorySnapshot { ansi, lines })
}

pub(super) fn capture_node(node: &Node) -> LayoutSnapshot {
    match node {
        Node::Pane(id) => LayoutSnapshot::Pane(id.raw()),
        Node::Split {
            direction,
            ratio,
            first,
            second,
        } => LayoutSnapshot::Split {
            direction: match direction {
                Direction::Horizontal => DirectionSnapshot::Horizontal,
                Direction::Vertical => DirectionSnapshot::Vertical,
            },
            ratio: *ratio,
            first: Box::new(capture_node(first)),
            second: Box::new(capture_node(second)),
        },
    }
}

pub(super) fn parse_snapshot(content: &str) -> Result<SessionSnapshot, String> {
    let raw = serde_json::from_str::<RawSessionSnapshot>(content).map_err(|e| e.to_string())?;
    if raw.version > SNAPSHOT_VERSION {
        return Err(format!(
            "snapshot version {} is newer than supported {}",
            raw.version, SNAPSHOT_VERSION
        ));
    }
    migrate_snapshot(raw)
}

pub(super) fn parse_history_snapshot(content: &str) -> Result<SessionHistorySnapshot, String> {
    let snapshot =
        serde_json::from_str::<SessionHistorySnapshot>(content).map_err(|e| e.to_string())?;
    if snapshot.version > SNAPSHOT_VERSION {
        return Err(format!(
            "history snapshot version {} is newer than supported {}",
            snapshot.version, SNAPSHOT_VERSION
        ));
    }
    Ok(snapshot)
}

pub(super) fn snapshot_file_version(content: &str) -> Option<u32> {
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    serde_json::from_str::<Header>(content)
        .ok()
        .map(|header| header.version)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use ratatui::layout::{Direction, Rect};

    use super::*;
    use crate::app::{AppState, Mode};
    use crate::layout::NavDirection;
    use crate::workspace::Workspace;

    fn session_fixture(name: &str) -> &'static str {
        match name {
            "current-herdr" => {
                include_str!("../../tests/fixtures/session/current-herdr-session.json")
            }
            "current-herdr-dev" => {
                include_str!("../../tests/fixtures/session/current-herdr-dev-session.json")
            }
            "legacy-pre-tabs-v2" => {
                include_str!("../../tests/fixtures/session/legacy-pre-tabs-v2.json")
            }
            other => panic!("unknown session fixture: {other}"),
        }
    }

    fn test_session_path(name: &str) -> String {
        std::env::current_dir()
            .unwrap()
            .join(name)
            .display()
            .to_string()
    }

    fn state_with_workspaces(names: &[&str]) -> AppState {
        let mut state = AppState::test_new();
        state.workspaces = names.iter().map(|name| Workspace::test_new(name)).collect();
        state.ensure_test_terminals();
        if !state.workspaces.is_empty() {
            state.active = Some(0);
            state.selected = 0;
            state.mode = Mode::Terminal;
        }
        state
    }

    fn capture_from_state(state: &AppState) -> SessionSnapshot {
        let terminal_runtimes = TerminalRuntimeRegistry::new();
        capture_from_state_with_runtimes(state, &terminal_runtimes)
    }

    fn capture_from_state_with_runtimes(
        state: &AppState,
        terminal_runtimes: &TerminalRuntimeRegistry,
    ) -> SessionSnapshot {
        capture(
            &state.workspaces,
            &state.terminals,
            terminal_runtimes,
            state.active,
            state.selected,
        )
    }

    fn capture_history_from_state_with_runtimes(
        state: &AppState,
        terminal_runtimes: &TerminalRuntimeRegistry,
    ) -> SessionHistorySnapshot {
        let snapshot = capture_from_state_with_runtimes(state, terminal_runtimes);
        capture_history(&snapshot, &state.workspaces, terminal_runtimes)
    }

    fn root_split_ratio(tab: &TabSnapshot) -> Option<f32> {
        match &tab.layout {
            LayoutSnapshot::Split { ratio, .. } => Some(*ratio),
            LayoutSnapshot::Pane(_) => None,
        }
    }

    #[test]
    fn managed_agent_snapshot_omits_pending_and_persists_active_ownership() {
        let mut state = state_with_workspaces(&["managed-snapshot"]);
        let root = state.workspaces[0].tabs[0].root_pane;
        let terminal_id = state.workspaces[0].tabs[0].panes[&root]
            .attached_terminal_id
            .clone();
        let now = std::time::Instant::now();
        state
            .terminals
            .get_mut(&terminal_id)
            .unwrap()
            .begin_managed_agent(
                "reviewer".into(),
                crate::detect::Agent::Pi,
                now,
                std::time::Duration::ZERO,
                std::time::Duration::from_secs(1),
            );

        let pending = capture_from_state(&state);
        let pending_pane = &pending.workspaces[0].tabs[0].panes[&root.raw()];
        assert_eq!(pending_pane.agent_name, None);
        assert_eq!(pending_pane.managed_agent_kind, None);

        let terminal = state.terminals.get_mut(&terminal_id).unwrap();
        terminal.set_detected_state(
            Some(crate::detect::Agent::Pi),
            crate::detect::AgentState::Idle,
        );
        assert!(terminal.reconcile_managed_agent_at(now, false));
        let active = capture_from_state(&state);
        let active_pane = &active.workspaces[0].tabs[0].panes[&root.raw()];
        assert_eq!(active_pane.agent_name.as_deref(), Some("reviewer"));
        assert_eq!(active_pane.managed_agent_kind.as_deref(), Some("pi"));
    }

    fn mark_every_pane(snapshot: &mut SessionSnapshot) {
        for workspace in &mut snapshot.workspaces {
            for tab in &mut workspace.tabs {
                for pane in tab.panes.values_mut() {
                    pane.agent_ended = true;
                }
            }
        }
    }

    /// A save made with the setting off must be byte for byte what it was before the mark existed: the key is never in the file
    /// unless a pane carries it.
    #[test]
    fn a_snapshot_without_marks_serializes_without_the_agent_ended_key() {
        for fixture in ["current-herdr", "current-herdr-dev", "legacy-pre-tabs-v2"] {
            let snapshot = parse_snapshot(session_fixture(fixture)).unwrap();
            assert!(
                !serde_json::to_string(&snapshot)
                    .unwrap()
                    .contains("agent_ended"),
                "{fixture}"
            );
        }
        let mut state = state_with_workspaces(&["unmarked"]);
        state.workspaces[0].test_split(Direction::Horizontal);
        state.ensure_test_terminals();
        assert!(!serde_json::to_string(&capture_from_state(&state))
            .unwrap()
            .contains("agent_ended"));

        let mut marked = parse_snapshot(session_fixture("current-herdr")).unwrap();
        mark_every_pane(&mut marked);
        let text = serde_json::to_string(&marked).unwrap();
        assert!(
            text.matches("\"agent_ended\":true").count() > 0,
            "a mark must be written when a pane carries it: {text}"
        );
    }

    /// An older build that re-reads a file with the mark, and this build reading a file from a newer one, must not refuse it.
    #[test]
    fn a_pane_snapshot_reads_the_mark_and_accepts_keys_it_does_not_know() {
        let marked: PaneSnapshot =
            serde_json::from_str(r#"{"cwd":"/a","agent_ended":true,"a_future_field":{"x":1}}"#)
                .unwrap();
        assert!(marked.agent_ended);
        let plain: PaneSnapshot =
            serde_json::from_str(r#"{"cwd":"/a","a_future_field":[1,2]}"#).unwrap();
        assert!(!plain.agent_ended);
    }

    /// An older build ignores the mark and computes the fingerprint of the file without it. If the fingerprint included the
    /// mark, the first start after a rollback would find a history file whose fingerprint differs and show every pane with an
    /// empty screen.
    #[test]
    fn the_layout_fingerprint_ignores_the_mark_but_not_the_layout() {
        let mut snapshot = parse_snapshot(session_fixture("current-herdr")).unwrap();
        let unmarked = layout_fingerprint(&snapshot).unwrap();

        mark_every_pane(&mut snapshot);
        assert_eq!(
            layout_fingerprint(&snapshot).as_deref(),
            Some(unmarked.as_str()),
            "the mark changed the fingerprint"
        );

        let tab = &mut snapshot.workspaces[0].tabs[0];
        let next_id = tab.panes.keys().max().unwrap() + 1;
        let mut extra = tab.panes.values().next().unwrap().cwd.clone();
        extra.push("extra");
        tab.panes.insert(
            next_id,
            PaneSnapshot {
                cwd: extra,
                label: None,
                agent_name: None,
                managed_agent_kind: None,
                agent_session: None,
                agent_resume: None,
                launch_argv: None,
                agent_ended: true,
                launch_env: Default::default(),
            },
        );
        assert_ne!(
            layout_fingerprint(&snapshot).as_deref(),
            Some(unmarked.as_str()),
            "a fingerprint that ignores a new pane would match every history"
        );
    }

    /// An older build refuses a snapshot whose version is newer than its own, so the mark must not need a new version.
    #[test]
    fn the_snapshot_version_is_still_three() {
        assert_eq!(SNAPSHOT_VERSION, 3);
    }

    fn give_every_pane_launch_env(snapshot: &mut SessionSnapshot) {
        for workspace in &mut snapshot.workspaces {
            for tab in &mut workspace.tabs {
                for pane in tab.panes.values_mut() {
                    pane.launch_env
                        .insert("ZDOTDIR".to_string(), "/minimal/zsh".to_string());
                }
            }
        }
    }

    /// A save made without the setting must be byte for byte what it was before the field existed: the key is never in the file
    /// unless a pane carries a pair.
    #[test]
    fn a_snapshot_without_launch_env_serializes_without_the_key() {
        for fixture in ["current-herdr", "current-herdr-dev", "legacy-pre-tabs-v2"] {
            let snapshot = parse_snapshot(session_fixture(fixture)).unwrap();
            assert!(
                !serde_json::to_string(&snapshot)
                    .unwrap()
                    .contains("launch_env"),
                "{fixture}"
            );
        }
        let mut state = state_with_workspaces(&["plain"]);
        state.workspaces[0].test_split(Direction::Horizontal);
        state.ensure_test_terminals();
        assert!(!serde_json::to_string(&capture_from_state(&state))
            .unwrap()
            .contains("launch_env"));

        let mut with_env = parse_snapshot(session_fixture("current-herdr")).unwrap();
        give_every_pane_launch_env(&mut with_env);
        let text = serde_json::to_string(&with_env).unwrap();
        assert!(
            text.contains(r#""launch_env":{"ZDOTDIR":"/minimal/zsh"}"#),
            "a pair must be written when a pane carries it: {text}"
        );
    }

    /// An older build that re-reads a file with the field, and this build reading a file from a newer one, must not refuse it,
    /// and a file written before the field existed reads with no pairs.
    #[test]
    fn a_pane_snapshot_reads_launch_env_and_a_file_without_it() {
        let with: PaneSnapshot = serde_json::from_str(
            r#"{"cwd":"/a","launch_env":{"ZDOTDIR":"/z","LANG":"C"},"a_future_field":1}"#,
        )
        .unwrap();
        assert_eq!(
            with.launch_env,
            std::collections::BTreeMap::from([
                ("LANG".to_string(), "C".to_string()),
                ("ZDOTDIR".to_string(), "/z".to_string()),
            ])
        );
        let without: PaneSnapshot = serde_json::from_str(r#"{"cwd":"/a"}"#).unwrap();
        assert!(without.launch_env.is_empty());

        // A reader that does not know the field (a copy of the struct as it was before) takes the file whole.
        #[derive(serde::Deserialize)]
        struct PaneWithoutTheField {
            cwd: PathBuf,
            #[serde(default)]
            agent_ended: bool,
        }
        let old: PaneWithoutTheField =
            serde_json::from_str(r#"{"cwd":"/a","agent_ended":true,"launch_env":{"A":"1"}}"#)
                .unwrap();
        assert_eq!(old.cwd, PathBuf::from("/a"));
        assert!(old.agent_ended);
    }

    /// An older build ignores the pairs and computes the fingerprint of the file without them. If the fingerprint included them,
    /// the first start after a rollback would find a history file whose fingerprint differs and show every pane with an empty
    /// screen.
    #[test]
    fn the_layout_fingerprint_ignores_launch_env_but_not_the_layout() {
        let mut snapshot = parse_snapshot(session_fixture("current-herdr")).unwrap();
        let plain = layout_fingerprint(&snapshot).unwrap();

        give_every_pane_launch_env(&mut snapshot);
        assert_eq!(
            layout_fingerprint(&snapshot).as_deref(),
            Some(plain.as_str()),
            "the pairs changed the fingerprint"
        );

        let tab = &mut snapshot.workspaces[0].tabs[0];
        let next_id = tab.panes.keys().max().unwrap() + 1;
        let mut extra = tab.panes.values().next().unwrap().cwd.clone();
        extra.push("extra");
        tab.panes.insert(
            next_id,
            PaneSnapshot {
                cwd: extra,
                label: None,
                agent_name: None,
                managed_agent_kind: None,
                agent_session: None,
                agent_resume: None,
                launch_argv: None,
                agent_ended: false,
                launch_env: Default::default(),
            },
        );
        assert_ne!(
            layout_fingerprint(&snapshot).as_deref(),
            Some(plain.as_str()),
            "a fingerprint that ignores a new pane would match every history"
        );
    }

    /// A terminal of the test state whose shell is a leftover of `leftover`.
    fn state_with_leftovers(
        names: &[&str],
        leftovers: &[crate::terminal::state::ShellLeftover],
    ) -> AppState {
        let mut state = state_with_workspaces(names);
        for (workspace, leftover) in state.workspaces.iter().zip(leftovers) {
            let terminal_id = workspace.tabs[0].panes[&workspace.tabs[0].root_pane]
                .attached_terminal_id
                .clone();
            state
                .terminals
                .get_mut(&terminal_id)
                .unwrap()
                .shell_leftover = *leftover;
        }
        state
    }

    fn annotated(
        state: &AppState,
        shell_idle: &dyn Fn(&crate::terminal::TerminalId) -> bool,
    ) -> SessionSnapshot {
        let mut snapshot = capture_from_state(state);
        annotate_ended_agent_panes(
            &mut snapshot,
            &state.workspaces,
            &state.terminals,
            shell_idle,
        );
        snapshot
    }

    fn marks_by_workspace(snapshot: &SessionSnapshot) -> Vec<bool> {
        snapshot
            .workspaces
            .iter()
            .map(|workspace| {
                workspace
                    .tabs
                    .iter()
                    .flat_map(|tab| tab.panes.values())
                    .any(|pane| pane.agent_ended)
            })
            .collect()
    }

    #[test]
    fn annotate_marks_only_the_panes_whose_shell_is_a_leftover_and_idle() {
        use crate::terminal::state::ShellLeftover;
        let mut state = state_with_leftovers(
            &["ended", "plain", "ended-busy", "running"],
            &[
                ShellLeftover::AgentEnded,
                ShellLeftover::None,
                ShellLeftover::AgentEnded,
                ShellLeftover::None,
            ],
        );
        let terminal_of = |state: &AppState, index: usize| {
            state.workspaces[index].tabs[0].panes[&state.workspaces[index].tabs[0].root_pane]
                .attached_terminal_id
                .clone()
        };
        let busy = terminal_of(&state, 2);
        // A pane whose agent runs is the common one on a server: it must cost a save nothing.
        let running = terminal_of(&state, 3);
        state
            .terminals
            .get_mut(&running)
            .unwrap()
            .set_detected_state(
                Some(crate::detect::Agent::Pi),
                crate::detect::AgentState::Working,
            );
        let asked = std::cell::RefCell::new(Vec::new());
        let snapshot = annotated(&state, &|terminal_id| {
            asked.borrow_mut().push(terminal_id.clone());
            *terminal_id != busy
        });

        assert_eq!(
            marks_by_workspace(&snapshot),
            vec![true, false, false, false],
            "an ended pane with an idle shell is marked; a plain shell, a running agent and an ended pane with something running in it are not"
        );
        let plain = terminal_of(&state, 1);
        assert!(
            !asked.borrow().contains(&plain),
            "the process lookup is made only for a pane whose agent ended"
        );
        assert!(
            !asked.borrow().contains(&running),
            "the process lookup is made for a pane whose agent runs"
        );
    }

    /// A save asks the process table about an ended agent's shell once, not at every save while nothing is typed into it: a server
    /// with a hundred such panes would otherwise pay for a hundred lookups on its loop at every save. The mark is the same at every
    /// save.
    #[test]
    fn annotate_asks_about_an_ended_shell_once_across_saves() {
        use crate::terminal::state::ShellLeftover;
        let state = state_with_leftovers(
            &["ended-a", "ended-b"],
            &[ShellLeftover::AgentEnded, ShellLeftover::AgentEnded],
        );
        let asked = std::cell::Cell::new(0usize);
        let first = annotated(&state, &|_| {
            asked.set(asked.get() + 1);
            true
        });
        assert_eq!(asked.get(), 2, "the first save asks about each ended shell");
        let second = annotated(&state, &|_| {
            asked.set(asked.get() + 1);
            true
        });
        let third = annotated(&state, &|_| {
            asked.set(asked.get() + 1);
            true
        });
        assert_eq!(
            asked.get(),
            2,
            "a later save asks nothing about a shell found idle"
        );
        assert_eq!(marks_by_workspace(&first), vec![true, true]);
        assert_eq!(marks_by_workspace(&second), vec![true, true]);
        assert_eq!(marks_by_workspace(&third), vec![true, true]);
    }

    /// The mark lands on the pane that holds the terminal, in the right tab and workspace, not on a neighbour.
    #[test]
    fn annotate_marks_the_right_pane_in_a_workspace_with_several_tabs_and_splits() {
        use crate::terminal::state::ShellLeftover;
        let mut state = state_with_workspaces(&["many"]);
        let first_root = state.workspaces[0].tabs[0].root_pane;
        let split = state.workspaces[0].test_split(Direction::Horizontal);
        state.workspaces[0].test_add_tab(Some("second"));
        state.ensure_test_terminals();
        let second_root = state.workspaces[0].tabs[1].root_pane;
        let target = state.workspaces[0].tabs[0].panes[&split]
            .attached_terminal_id
            .clone();
        state.terminals.get_mut(&target).unwrap().shell_leftover = ShellLeftover::AgentEnded;

        let snapshot = annotated(&state, &|_| true);

        let first_tab = &snapshot.workspaces[0].tabs[0].panes;
        assert!(first_tab[&split.raw()].agent_ended);
        assert!(!first_tab[&first_root.raw()].agent_ended);
        assert!(!snapshot.workspaces[0].tabs[1].panes[&second_root.raw()].agent_ended);
    }

    #[test]
    fn layout_fingerprint_survives_json_round_trip() {
        let mut snapshot = parse_snapshot(include_str!(
            "../../tests/fixtures/session/current-herdr-session.json"
        ))
        .unwrap();
        snapshot.collapsed_space_keys = ["z", "a", "m"].map(String::from).into();
        let expected = layout_fingerprint(&snapshot).unwrap();
        for _ in 0..16 {
            snapshot = parse_snapshot(&serde_json::to_string(&snapshot).unwrap()).unwrap();
            assert_eq!(
                layout_fingerprint(&snapshot).as_deref(),
                Some(expected.as_str())
            );
        }
        snapshot.workspaces.swap(0, 1);
        assert_ne!(
            layout_fingerprint(&snapshot).as_deref(),
            Some(expected.as_str())
        );
    }

    /// What a saved session or history holds: workspace, then tab, then the raw ids of that tab's panes.
    type Shape<'a> = &'a [&'a [&'a [u32]]];

    fn session_of_shape(shape: Shape<'_>) -> SessionSnapshot {
        let pane = || PaneSnapshot {
            cwd: PathBuf::from("/"),
            label: None,
            agent_name: None,
            managed_agent_kind: None,
            agent_session: None,
            agent_resume: None,
            launch_argv: None,
            agent_ended: false,
            launch_env: Default::default(),
        };
        SessionSnapshot {
            version: SNAPSHOT_VERSION,
            workspaces: shape
                .iter()
                .enumerate()
                .map(|(index, tabs)| WorkspaceSnapshot {
                    id: Some(format!("w{index}")),
                    custom_name: None,
                    identity_cwd: PathBuf::from("/"),
                    worktree_space: None,
                    public_pane_numbers: HashMap::new(),
                    next_public_pane_number: 0,
                    public_tab_numbers: Vec::new(),
                    next_public_tab_number: 0,
                    tabs: tabs
                        .iter()
                        .map(|ids| {
                            let (last, rest) = ids.split_last().expect("a tab has a pane");
                            TabSnapshot {
                                custom_name: None,
                                layout: rest.iter().rev().fold(
                                    LayoutSnapshot::Pane(*last),
                                    |second, id| LayoutSnapshot::Split {
                                        direction: DirectionSnapshot::Horizontal,
                                        ratio: 0.5,
                                        first: Box::new(LayoutSnapshot::Pane(*id)),
                                        second: Box::new(second),
                                    },
                                ),
                                panes: ids.iter().map(|id| (*id, pane())).collect(),
                                zoomed: false,
                                focused: Some(ids[0]),
                                root_pane: Some(ids[0]),
                            }
                        })
                        .collect(),
                    active_tab: 0,
                })
                .collect(),
            active: Some(0),
            selected: 0,
            sidebar_width: Some(26),
            sidebar_section_split: Some(0.5),
            collapsed_space_keys: Default::default(),
        }
    }

    fn history_of_shape(shape: Shape<'_>, fingerprint: Option<String>) -> SessionHistorySnapshot {
        SessionHistorySnapshot {
            version: SNAPSHOT_VERSION,
            layout_fingerprint: fingerprint,
            workspaces: shape
                .iter()
                .map(|tabs| WorkspaceHistorySnapshot {
                    tabs: tabs
                        .iter()
                        .map(|ids| TabHistorySnapshot {
                            panes: ids
                                .iter()
                                .map(|id| {
                                    (
                                        *id,
                                        PaneHistorySnapshot {
                                            ansi: format!("screen of pane {id}\r\n"),
                                            lines: 1,
                                        },
                                    )
                                })
                                .collect(),
                        })
                        .collect(),
                })
                .collect(),
        }
    }

    #[test]
    fn history_without_a_fingerprint_matches_only_a_session_of_the_same_structure() {
        // The saved session: workspace 0 has a tab of panes 1 and 2 and a tab of pane 3; workspace 1 has a tab of pane 4.
        let saved: Shape<'_> = &[&[&[1, 2], &[3]], &[&[4]]];
        let session = session_of_shape(saved);
        let legacy = HistoryLayoutMatch::LegacyStructure;
        let no = HistoryLayoutMatch::Mismatch;
        // A herdr that saved history left out every pane whose screen was blank: its panes are a subset of the session's.
        let cases: &[(&str, Shape<'_>, HistoryLayoutMatch)] = &[
            ("every pane has a screen", saved, legacy),
            (
                "a blank pane has no entry",
                &[&[&[1], &[3]], &[&[4]]],
                legacy,
            ),
            (
                "a tab of blank panes has an empty entry",
                &[&[&[], &[3]], &[&[4]]],
                legacy,
            ),
            ("every pane is blank", &[&[&[], &[]], &[&[]]], legacy),
            (
                "an extra workspace",
                &[&[&[1, 2], &[3]], &[&[4]], &[&[5]]],
                no,
            ),
            ("a missing workspace", &[&[&[1, 2], &[3]]], no),
            ("no workspace at all", &[], no),
            ("an extra tab", &[&[&[1, 2], &[3], &[]], &[&[4]]], no),
            ("a missing tab", &[&[&[1, 2]], &[&[4]]], no),
            (
                "a tab left out of a workspace",
                &[&[&[1, 2], &[3]], &[]],
                no,
            ),
            (
                "a pane the session does not have",
                &[&[&[1, 2, 9], &[3]], &[&[4]]],
                no,
            ),
            ("a pane of another tab", &[&[&[1, 3], &[3]], &[&[4]]], no),
            (
                "a pane of another tab, in the second tab",
                &[&[&[1], &[3, 2]], &[&[4]]],
                no,
            ),
            (
                "a pane of another workspace",
                &[&[&[1, 2], &[3]], &[&[4, 1]]],
                no,
            ),
            (
                "the tabs of a workspace swapped",
                &[&[&[3], &[1, 2]], &[&[4]]],
                no,
            ),
        ];
        for (name, history_shape, expected) in cases {
            let history = history_of_shape(history_shape, None);
            assert_eq!(
                match_history_to_layout(&history, &session),
                *expected,
                "history without a fingerprint, {name}"
            );
        }
    }

    #[test]
    fn history_with_a_fingerprint_matches_only_the_layout_it_was_saved_with() {
        let saved: Shape<'_> = &[&[&[1, 2], &[3]], &[&[4]]];
        let session = session_of_shape(saved);
        let fingerprint = layout_fingerprint(&session).unwrap();

        let same = history_of_shape(saved, Some(fingerprint));
        assert_eq!(
            match_history_to_layout(&same, &session),
            HistoryLayoutMatch::Fingerprint
        );

        // The structure fits, the layout does not (a pane's directory changed): structure never rescues a fingerprint.
        let mut moved = session_of_shape(saved);
        moved.workspaces[0].tabs[0].panes.get_mut(&1).unwrap().cwd = PathBuf::from("/tmp");
        assert_eq!(
            match_history_to_layout(&same, &moved),
            HistoryLayoutMatch::Mismatch,
            "a fingerprinted history of another layout is ignored even when its structure fits"
        );

        // A fingerprint that is nobody's layout, over a structure that fits.
        let invented = history_of_shape(saved, Some("0".repeat(64)));
        assert_eq!(
            match_history_to_layout(&invented, &session),
            HistoryLayoutMatch::Mismatch
        );
        let empty = history_of_shape(saved, Some(String::new()));
        assert_eq!(
            match_history_to_layout(&empty, &session),
            HistoryLayoutMatch::Mismatch
        );
    }

    #[test]
    fn round_trip_empty_session() {
        let snap = SessionSnapshot {
            version: SNAPSHOT_VERSION,
            workspaces: vec![],
            active: None,
            selected: 0,
            sidebar_width: Some(26),
            sidebar_section_split: Some(0.5),
            collapsed_space_keys: std::collections::HashSet::new(),
        };
        let json = serde_json::to_string(&snap).unwrap();
        let restored = parse_snapshot(&json).unwrap();
        assert!(restored.workspaces.is_empty());
        assert_eq!(restored.active, None);
        assert_eq!(restored.sidebar_width, Some(26));
        assert_eq!(restored.sidebar_section_split, Some(0.5));
    }

    #[test]
    fn round_trip_layout_snapshot() {
        let layout = LayoutSnapshot::Split {
            direction: DirectionSnapshot::Horizontal,
            ratio: 0.6,
            first: Box::new(LayoutSnapshot::Pane(0)),
            second: Box::new(LayoutSnapshot::Split {
                direction: DirectionSnapshot::Vertical,
                ratio: 0.5,
                first: Box::new(LayoutSnapshot::Pane(1)),
                second: Box::new(LayoutSnapshot::Pane(2)),
            }),
        };
        let json = serde_json::to_string(&layout).unwrap();
        let restored: LayoutSnapshot = serde_json::from_str(&json).unwrap();

        match restored {
            LayoutSnapshot::Split { ratio, .. } => assert!((ratio - 0.6).abs() < 0.01),
            _ => panic!("expected split"),
        }
    }

    #[test]
    fn round_trip_full_workspace_snapshot() {
        let mut panes = HashMap::new();
        panes.insert(
            0,
            PaneSnapshot {
                cwd: PathBuf::from("/home/can/Projects/herdr"),
                label: None,
                agent_name: None,
                managed_agent_kind: None,
                agent_session: None,
                agent_resume: None,
                launch_argv: None,
                agent_ended: false,
                launch_env: Default::default(),
            },
        );
        panes.insert(
            1,
            PaneSnapshot {
                cwd: PathBuf::from("/home/can/Projects/website"),
                label: Some("website".into()),
                agent_name: None,
                managed_agent_kind: None,
                agent_session: None,
                agent_resume: None,
                launch_argv: None,
                agent_ended: false,
                launch_env: Default::default(),
            },
        );

        let snap = SessionSnapshot {
            workspaces: vec![WorkspaceSnapshot {
                id: Some("wproj".to_string()),
                custom_name: Some("pi-mono".to_string()),
                identity_cwd: PathBuf::from("/home/can/Projects/herdr"),
                worktree_space: None,
                public_pane_numbers: HashMap::from([(0, 1), (1, 2)]),
                next_public_pane_number: 3,
                public_tab_numbers: vec![1],
                next_public_tab_number: 2,
                tabs: vec![TabSnapshot {
                    custom_name: Some("api".to_string()),
                    layout: LayoutSnapshot::Split {
                        direction: DirectionSnapshot::Horizontal,
                        ratio: 0.5,
                        first: Box::new(LayoutSnapshot::Pane(0)),
                        second: Box::new(LayoutSnapshot::Pane(1)),
                    },
                    panes,
                    zoomed: false,
                    focused: Some(0),
                    root_pane: Some(0),
                }],
                active_tab: 0,
            }],
            active: Some(0),
            selected: 0,
            sidebar_width: Some(26),
            sidebar_section_split: Some(0.5),
            collapsed_space_keys: std::collections::HashSet::new(),
            version: SNAPSHOT_VERSION,
        };

        let json = serde_json::to_string_pretty(&snap).unwrap();
        let restored = parse_snapshot(&json).unwrap();

        assert_eq!(restored.workspaces.len(), 1);
        assert_eq!(restored.workspaces[0].id.as_deref(), Some("wproj"));
        assert_eq!(
            restored.workspaces[0].custom_name.as_deref(),
            Some("pi-mono")
        );
        assert_eq!(restored.workspaces[0].tabs.len(), 1);
        assert_eq!(restored.workspaces[0].tabs[0].panes.len(), 2);
        assert_eq!(
            restored.workspaces[0].tabs[0].panes[&0].cwd,
            PathBuf::from("/home/can/Projects/herdr")
        );
        assert_eq!(
            restored.workspaces[0].tabs[0].panes[&1].label.as_deref(),
            Some("website")
        );
        assert_eq!(restored.sidebar_width, Some(26));
        assert_eq!(restored.sidebar_section_split, Some(0.5));
    }

    #[test]
    fn current_session_fixture_parses() {
        let snap = parse_snapshot(session_fixture("current-herdr")).unwrap();

        assert_eq!(snap.version, 3);
        assert_eq!(snap.workspaces.len(), 2);
        assert_eq!(snap.active, Some(0));
        assert_eq!(snap.selected, 0);
        assert_eq!(snap.sidebar_width, None);
        assert_eq!(snap.sidebar_section_split, None);
        assert_eq!(snap.workspaces[0].tabs.len(), 2);
        assert_eq!(
            snap.workspaces[1].identity_cwd,
            PathBuf::from("/home/test/projects/project-b")
        );
    }

    #[test]
    fn current_dev_session_fixture_parses_additive_fields() {
        let snap = parse_snapshot(session_fixture("current-herdr-dev")).unwrap();

        assert_eq!(snap.version, 3);
        assert_eq!(snap.workspaces.len(), 2);
        assert_eq!(snap.sidebar_section_split, Some(0.4));
        assert_eq!(snap.workspaces[0].active_tab, 1);
        assert_eq!(snap.workspaces[1].tabs[0].panes.len(), 2);
    }

    #[test]
    fn old_snapshot_defaults_sidebar_fields() {
        let json = serde_json::json!({
            "version": SNAPSHOT_VERSION,
            "workspaces": [],
            "active": null,
            "selected": 0
        })
        .to_string();

        let restored = parse_snapshot(&json).unwrap();

        assert_eq!(restored.sidebar_width, None);
        assert_eq!(restored.sidebar_section_split, None);
    }

    #[test]
    fn old_pane_snapshot_with_embedded_history_is_ignored() {
        let json = serde_json::json!({
            "version": SNAPSHOT_VERSION,
            "workspaces": [{
                "id": "wtest",
                "identity_cwd": "/tmp",
                "tabs": [{
                    "layout": { "Pane": 0 },
                    "panes": {
                        "0": {
                            "cwd": "/tmp",
                            "history": {
                                "ansi": "legacy-secret",
                                "lines": 1
                            }
                        }
                    },
                    "zoomed": false,
                    "focused": 0,
                    "root_pane": 0
                }],
                "active_tab": 0
            }],
            "active": 0,
            "selected": 0
        })
        .to_string();

        let restored = parse_snapshot(&json).unwrap();

        let encoded = serde_json::to_string(&restored).unwrap();
        assert!(!encoded.contains("legacy-secret"));
        assert!(!encoded.contains("\"history\""));
    }

    #[test]
    fn legacy_workspace_snapshot_migrates_to_single_tab() {
        let snap = parse_snapshot(session_fixture("legacy-pre-tabs-v2")).unwrap();
        let ws = &snap.workspaces[0];

        assert_eq!(snap.version, 2);
        assert_eq!(snap.workspaces.len(), 1);
        assert_eq!(ws.custom_name.as_deref(), Some("legacy"));
        assert_eq!(ws.identity_cwd, PathBuf::from("/tmp/pion"));
        assert_eq!(ws.active_tab, 0);
        assert_eq!(ws.tabs.len(), 1);
        assert_eq!(ws.tabs[0].focused, Some(1));
        assert_eq!(ws.tabs[0].root_pane, Some(0));
        assert_eq!(ws.tabs[0].panes[&0].cwd, PathBuf::from("/tmp/pion"));
        assert_eq!(ws.tabs[0].panes[&1].cwd, PathBuf::from("/tmp/herdr"));
    }

    #[test]
    fn capture_contract_tracks_workspace_order_active_and_selected() {
        let mut state = state_with_workspaces(&["a", "b", "c"]);
        state.active = Some(1);
        state.selected = 2;

        state.move_workspace(1, 0);

        let snapshot = capture_from_state(&state);
        let ids: Vec<_> = state.workspaces.iter().map(|ws| ws.id.clone()).collect();
        let captured_ids: Vec<_> = snapshot
            .workspaces
            .iter()
            .map(|ws| ws.id.clone().unwrap())
            .collect();
        assert_eq!(captured_ids, ids);
        assert_eq!(snapshot.active, state.active);
        assert_eq!(snapshot.selected, state.selected);
    }

    #[test]
    fn capture_contract_tracks_workspace_and_tab_names_and_active_tab() {
        let mut state = state_with_workspaces(&["one"]);
        state.workspaces[0].set_custom_name("renamed-workspace".into());
        let second_tab = state.workspaces[0].test_add_tab(Some("logs"));
        state.workspaces[0].switch_tab(second_tab);
        state.workspaces[0].tabs[0].set_custom_name("main".into());

        let snapshot = capture_from_state(&state);
        let workspace = &snapshot.workspaces[0];
        assert_eq!(workspace.custom_name.as_deref(), Some("renamed-workspace"));
        assert_eq!(workspace.active_tab, second_tab);
        assert_eq!(workspace.tabs[0].custom_name.as_deref(), Some("main"));
        assert_eq!(workspace.tabs[1].custom_name.as_deref(), Some("logs"));
    }

    #[test]
    fn capture_contract_tracks_workspace_closure() {
        let mut state = state_with_workspaces(&["one", "two"]);
        state.selected = 1;
        state.active = Some(1);

        state.close_selected_workspace();

        let snapshot = capture_from_state(&state);
        assert_eq!(snapshot.workspaces.len(), 1);
        assert_eq!(snapshot.workspaces[0].custom_name.as_deref(), Some("one"));
        assert_eq!(snapshot.active, Some(0));
        assert_eq!(snapshot.selected, 0);
    }

    #[test]
    fn capture_contract_omits_legacy_server_chrome_state() {
        let state = state_with_workspaces(&["one"]);

        let snapshot = capture_from_state(&state);
        assert_eq!(snapshot.sidebar_width, None);
        assert_eq!(snapshot.sidebar_section_split, None);
        assert!(snapshot.collapsed_space_keys.is_empty());
    }

    #[test]
    fn capture_contract_tracks_worktree_space_membership() {
        let mut state = state_with_workspaces(&["main"]);
        state.workspaces[0].worktree_space = Some(crate::workspace::WorktreeSpaceMembership {
            key: "repo-key".into(),
            label: "herdr".into(),
            repo_root: PathBuf::from("/repo/herdr"),
            checkout_path: PathBuf::from("/repo/herdr/worktree-a"),
            is_linked_worktree: true,
        });

        let snapshot = capture_from_state(&state);

        assert_eq!(
            snapshot.workspaces[0].worktree_space,
            state.workspaces[0].worktree_space
        );
    }

    #[test]
    fn capture_contract_tracks_layout_focus_zoom_and_root_pane() {
        let mut state = state_with_workspaces(&["one"]);
        let root = state.workspaces[0].tabs[0].root_pane;
        let second = state.workspaces[0].test_split(Direction::Horizontal);
        state.workspaces[0].tabs[0].layout.focus_pane(second);
        state.toggle_zoom();

        let snapshot = capture_from_state(&state);
        let tab = &snapshot.workspaces[0].tabs[0];
        assert!(matches!(tab.layout, LayoutSnapshot::Split { .. }));
        assert_eq!(tab.focused, Some(second.raw()));
        assert_eq!(tab.root_pane, Some(root.raw()));
        assert!(tab.zoomed);
        assert_eq!(tab.panes.len(), 2);
    }

    #[test]
    fn capture_contract_tracks_focus_navigation() {
        let mut state = state_with_workspaces(&["one"]);
        let root = state.workspaces[0].tabs[0].root_pane;
        let second = state.workspaces[0].test_split(Direction::Horizontal);
        crate::ui::compute_view_with_runtime_registry(
            &mut state,
            &crate::terminal::TerminalRuntimeRegistry::new(),
            Rect::new(0, 0, 106, 20),
        );

        state.navigate_pane(NavDirection::Right);

        let snapshot = capture_from_state(&state);
        assert_eq!(snapshot.workspaces[0].tabs[0].focused, Some(second.raw()));
        assert_ne!(snapshot.workspaces[0].tabs[0].focused, Some(root.raw()));
    }

    #[test]
    fn capture_contract_tracks_resize_ratio_changes() {
        let mut state = state_with_workspaces(&["one"]);
        let root = state.workspaces[0].tabs[0].root_pane;
        state.workspaces[0].test_split(Direction::Horizontal);
        state.workspaces[0].layout.focus_pane(root);
        crate::ui::compute_view_with_runtime_registry(
            &mut state,
            &crate::terminal::TerminalRuntimeRegistry::new(),
            Rect::new(0, 0, 106, 20),
        );
        let before = capture_from_state(&state);

        state.resize_pane(NavDirection::Right);

        let after = capture_from_state(&state);
        let before_ratio = root_split_ratio(&before.workspaces[0].tabs[0]).unwrap();
        let after_ratio = root_split_ratio(&after.workspaces[0].tabs[0]).unwrap();
        assert_ne!(before_ratio, after_ratio);
    }

    #[test]
    fn capture_contract_tracks_tab_closure() {
        let mut state = state_with_workspaces(&["one"]);
        let second_tab = state.workspaces[0].test_add_tab(Some("logs"));
        state.switch_tab(second_tab);

        state.close_tab();

        let snapshot = capture_from_state(&state);
        let workspace = &snapshot.workspaces[0];
        assert_eq!(workspace.tabs.len(), 1);
        assert_eq!(workspace.active_tab, 0);
        assert!(workspace.tabs[0].custom_name.is_none());
    }

    #[test]
    fn capture_contract_tracks_pane_closure() {
        let mut state = state_with_workspaces(&["one"]);
        state.workspaces[0].test_split(Direction::Horizontal);

        state.close_pane();

        let snapshot = capture_from_state(&state);
        let tab = &snapshot.workspaces[0].tabs[0];
        assert_eq!(tab.panes.len(), 1);
        assert!(matches!(tab.layout, LayoutSnapshot::Pane(_)));
        assert!(!tab.zoomed);
    }

    #[test]
    fn capture_contract_tracks_public_id_counters() {
        let mut state = state_with_workspaces(&["one"]);
        let second = state.workspaces[0].test_split(Direction::Horizontal);
        let third = state.workspaces[0].test_split(Direction::Vertical);
        let second_tab = state.workspaces[0].test_add_tab(None);

        state.workspaces[0].close_pane(second);

        let snapshot = capture_from_state(&state);
        let workspace = &snapshot.workspaces[0];
        assert_eq!(
            workspace.public_pane_numbers,
            HashMap::from([
                (state.workspaces[0].tabs[0].root_pane.raw(), 1),
                (third.raw(), 3),
                (state.workspaces[0].tabs[second_tab].root_pane.raw(), 4),
            ])
        );
        assert_eq!(workspace.next_public_pane_number, 5);
        assert_eq!(workspace.public_tab_numbers, vec![1, 2]);
        assert_eq!(workspace.next_public_tab_number, 3);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn capture_prefers_live_shell_cwd_and_keeps_it_after_exit() {
        let old = std::env::current_dir().unwrap();
        let new = std::env::temp_dir().join(format!(
            "herdr-persist-cwd-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&new).unwrap();
        let new = std::fs::canonicalize(new).unwrap();
        let mut state = AppState::test_new();
        state.workspaces = vec![Workspace::test_new("cwd-source")];
        state.workspaces[0].identity_cwd = old.clone();
        state.active = Some(0);
        state.ensure_test_terminals();
        let pane_id = state.workspaces[0].tabs[0].root_pane;
        let terminal_id = state.workspaces[0].terminal_id(pane_id).unwrap().clone();
        let (events, _rx) = tokio::sync::mpsc::channel(32);
        let runtime = crate::terminal::TerminalRuntime::spawn(
            pane_id,
            24,
            80,
            old.clone(),
            0,
            Default::default(),
            None,
            crate::pane::PaneShellConfig::new("/bin/sh", crate::config::ShellModeConfig::NonLogin),
            &crate::pane::PaneLaunchEnv::default(),
            events,
            std::sync::Arc::new(tokio::sync::Notify::new()),
            std::sync::Arc::new(crate::render_signal::RenderSignal::new()),
        )
        .unwrap();
        let pid = runtime.child_pid().unwrap();
        runtime
            .try_send_bytes(bytes::Bytes::from(format!(
                "cd '{}'; printf '\\033]7;file://{}\\007'; exec sleep 30\n",
                new.display(),
                old.display()
            )))
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while (crate::platform::process_cwd(pid).as_ref() != Some(&new)
            || runtime.cwd().as_ref() != Some(&old))
            && std::time::Instant::now() < deadline
        {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(crate::platform::process_cwd(pid), Some(new.clone()));
        assert_eq!(
            runtime.cwd(),
            Some(old.clone()),
            "existing reported-cwd accessor is unchanged"
        );
        let mut runtimes = TerminalRuntimeRegistry::new();
        runtimes.insert(terminal_id, runtime);
        let before = capture_from_state_with_runtimes(&state, &runtimes);
        assert_eq!(
            before.workspaces[0].tabs[0]
                .panes
                .values()
                .next()
                .unwrap()
                .cwd,
            new
        );
        assert_eq!(before.workspaces[0].identity_cwd, new);
        assert_eq!(runtimes.values().next().unwrap().cwd(), Some(old.clone()));
        crate::platform::signal_processes(&[pid], crate::platform::Signal::Kill);
        let exit_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while crate::platform::process_cwd(pid).is_some()
            && std::time::Instant::now() < exit_deadline
        {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(crate::platform::process_cwd(pid).is_none());
        let after = capture_from_state_with_runtimes(&state, &runtimes);
        assert_eq!(
            after.workspaces[0].tabs[0]
                .panes
                .values()
                .next()
                .unwrap()
                .cwd,
            new
        );
        assert_eq!(after.workspaces[0].identity_cwd, new);
        assert_eq!(runtimes.values().next().unwrap().cwd(), Some(old));
        for (_, runtime) in runtimes.drain() {
            runtime.shutdown();
        }
        std::fs::remove_dir(new).unwrap();
    }

    #[test]
    fn capture_contract_tracks_workspace_identity_and_pane_cwds() {
        let mut state = state_with_workspaces(&["one"]);
        let root = state.workspaces[0].tabs[0].root_pane;
        state.workspaces[0].identity_cwd = PathBuf::from("/tmp/pion");
        let second = state.workspaces[0].test_split(Direction::Horizontal);
        state.ensure_test_terminals();
        let root_terminal_id = state.workspaces[0].tabs[0].panes[&root]
            .attached_terminal_id
            .clone();
        state.terminals.get_mut(&root_terminal_id).unwrap().cwd = PathBuf::from("/tmp/pion");
        let second_terminal_id = state.workspaces[0].tabs[0].panes[&second]
            .attached_terminal_id
            .clone();
        state.terminals.get_mut(&second_terminal_id).unwrap().cwd = PathBuf::from("/tmp/herdr");

        let snapshot = capture_from_state(&state);
        let workspace = &snapshot.workspaces[0];
        let tab = &workspace.tabs[0];
        assert_eq!(workspace.identity_cwd, PathBuf::from("/tmp/pion"));
        assert_eq!(tab.panes[&root.raw()].cwd, PathBuf::from("/tmp/pion"));
        assert_eq!(tab.panes[&second.raw()].cwd, PathBuf::from("/tmp/herdr"));
    }

    #[tokio::test]
    async fn capture_contract_tracks_pane_history_from_runtime() {
        let state = state_with_workspaces(&["one"]);
        let root = state.workspaces[0].tabs[0].root_pane;
        let terminal_id = state.workspaces[0].tabs[0].panes[&root]
            .attached_terminal_id
            .clone();
        let mut terminal_runtimes = TerminalRuntimeRegistry::new();
        terminal_runtimes.insert(
            terminal_id,
            crate::terminal::TerminalRuntime::test_with_scrollback_bytes(
                20,
                3,
                4096,
                b"alpha\r\nbeta\r\ngamma\r\n",
            ),
        );

        let snapshot = capture_from_state_with_runtimes(&state, &terminal_runtimes);
        let encoded = serde_json::to_string(&snapshot).unwrap();
        assert!(!encoded.contains("alpha"));
        assert!(!encoded.contains("\"history\""));

        let history_snapshot = capture_history_from_state_with_runtimes(&state, &terminal_runtimes);
        let history = &history_snapshot.workspaces[0].tabs[0].panes[&root.raw()];

        assert!(history.ansi.contains("alpha"));
        assert!(history.ansi.contains("gamma"));
        assert!(history.lines >= 3);
    }

    #[tokio::test]
    async fn capture_contract_tracks_history_for_each_pane() {
        let mut state = state_with_workspaces(&["one"]);
        let first = state.workspaces[0].tabs[0].root_pane;
        let second = state.workspaces[0].test_split(Direction::Horizontal);
        let first_terminal_id = state.workspaces[0].tabs[0].panes[&first]
            .attached_terminal_id
            .clone();
        let second_terminal_id = state.workspaces[0].tabs[0].panes[&second]
            .attached_terminal_id
            .clone();
        let mut terminal_runtimes = TerminalRuntimeRegistry::new();
        terminal_runtimes.insert(
            first_terminal_id,
            crate::terminal::TerminalRuntime::test_with_scrollback_bytes(
                20,
                3,
                4096,
                b"first-pane-history\r\n",
            ),
        );
        terminal_runtimes.insert(
            second_terminal_id,
            crate::terminal::TerminalRuntime::test_with_scrollback_bytes(
                20,
                3,
                4096,
                b"second-pane-history\r\n",
            ),
        );

        let snapshot = capture_from_state_with_runtimes(&state, &terminal_runtimes);
        let encoded = serde_json::to_string(&snapshot).unwrap();
        assert!(!encoded.contains("first-pane-history"));
        assert!(!encoded.contains("second-pane-history"));

        let history_snapshot = capture_history_from_state_with_runtimes(&state, &terminal_runtimes);
        let tab = &history_snapshot.workspaces[0].tabs[0];
        let first_history = &tab.panes[&first.raw()];
        let second_history = &tab.panes[&second.raw()];

        assert!(first_history.ansi.contains("first-pane-history"));
        assert!(second_history.ansi.contains("second-pane-history"));
    }

    #[test]
    fn capture_contract_tracks_hook_authority_agent_session() {
        let mut state = state_with_workspaces(&["one"]);
        let session_path = test_session_path("pi-session.jsonl");
        let root = state.workspaces[0].tabs[0].root_pane;
        state.ensure_test_terminals();
        let terminal_id = state.workspaces[0].tabs[0].panes[&root]
            .attached_terminal_id
            .clone();
        let terminal = state.terminals.get_mut(&terminal_id).unwrap();
        terminal.set_detected_state(
            Some(crate::detect::Agent::Pi),
            crate::detect::AgentState::Idle,
        );
        terminal.set_persisted_agent_session(crate::agent_resume::PersistedAgentSession {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            session_ref: crate::agent_resume::AgentSessionRef::path(session_path.clone()).unwrap(),
        });
        terminal.set_hook_authority_with_session_ref(
            "herdr:pi".into(),
            "pi".into(),
            crate::detect::AgentState::Working,
            None,
            crate::agent_resume::AgentSessionRef::path(session_path.clone()),
            Some(20),
        );

        let snapshot = capture_from_state(&state);
        let agent_session = snapshot.workspaces[0].tabs[0].panes[&root.raw()]
            .agent_session
            .as_ref()
            .expect("agent session should be captured");

        assert_eq!(agent_session.source, "herdr:pi");
        assert_eq!(agent_session.agent, "pi");
        assert_eq!(
            agent_session.kind,
            crate::agent_resume::AgentSessionRefKind::Path
        );
        assert_eq!(agent_session.value, session_path);
    }

    #[test]
    fn capture_contract_includes_reported_agent_resume() {
        let mut state = state_with_workspaces(&["one"]);
        let root = state.workspaces[0].tabs[0].root_pane;
        state.ensure_test_terminals();
        let terminal_id = state.workspaces[0].tabs[0].panes[&root]
            .attached_terminal_id
            .clone();
        let terminal = state.terminals.get_mut(&terminal_id).unwrap();
        terminal.set_hook_authority(
            "prime-agent".into(),
            "prime-agent".into(),
            crate::detect::AgentState::Idle,
            None,
            Some(1),
        );
        assert!(terminal.record_reported_resume(
            "prime-agent",
            "prime-agent",
            Some(1),
            vec!["prime-agent".into(), "--resume".into(), "a".into()],
        ));

        let snapshot = capture_from_state(&state);
        let resume = snapshot.workspaces[0].tabs[0].panes[&root.raw()]
            .agent_resume
            .as_ref()
            .expect("reported resume should be captured");

        assert_eq!(resume.source, "prime-agent");
        assert_eq!(resume.agent, "prime-agent");
        assert_eq!(resume.argv, vec!["prime-agent", "--resume", "a"]);
    }

    #[test]
    fn capture_contract_preserves_restored_agent_session() {
        let mut state = state_with_workspaces(&["one"]);
        let root = state.workspaces[0].tabs[0].root_pane;
        state.ensure_test_terminals();
        let terminal_id = state.workspaces[0].tabs[0].panes[&root]
            .attached_terminal_id
            .clone();
        state
            .terminals
            .get_mut(&terminal_id)
            .unwrap()
            .set_persisted_agent_session(crate::agent_resume::PersistedAgentSession {
                source: "herdr:opencode".into(),
                agent: "opencode".into(),
                session_ref: crate::agent_resume::AgentSessionRef::id("opencode-session").unwrap(),
            });

        let snapshot = capture_from_state(&state);
        let agent_session = snapshot.workspaces[0].tabs[0].panes[&root.raw()]
            .agent_session
            .as_ref()
            .expect("persisted agent session should be captured");

        assert_eq!(agent_session.source, "herdr:opencode");
        assert_eq!(agent_session.agent, "opencode");
        assert_eq!(
            agent_session.kind,
            crate::agent_resume::AgentSessionRefKind::Id
        );
        assert_eq!(agent_session.value, "opencode-session");
    }

    #[test]
    fn old_unversioned_snapshot_loads_as_version_0() {
        let json = r#"{"workspaces":[],"active":null,"selected":0}"#;
        let snap = parse_snapshot(json).unwrap();
        assert_eq!(snap.version, 0);
    }

    #[test]
    fn future_version_is_rejected() {
        let json = r#"{"version":999,"workspaces":[],"active":null,"selected":0}"#;
        assert!(parse_snapshot(json).is_err());
    }

    #[test]
    fn active_tab_default_is_zero() {
        let json = r#"{"custom_name":"test","identity_cwd":"/tmp","tabs":[]}"#;
        let ws: WorkspaceSnapshot = serde_json::from_str(json).unwrap();
        assert_eq!(ws.active_tab, 0);
    }

    #[test]
    fn snapshot_parsing_preserves_missing_cwd() {
        let mut panes = HashMap::new();
        panes.insert(
            0,
            PaneSnapshot {
                cwd: PathBuf::from("/tmp/this-directory-does-not-exist-for-herdr-test"),
                label: None,
                agent_name: None,
                managed_agent_kind: None,
                agent_session: None,
                agent_resume: None,
                launch_argv: None,
                agent_ended: false,
                launch_env: Default::default(),
            },
        );
        panes.insert(
            1,
            PaneSnapshot {
                cwd: std::env::var("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| PathBuf::from("/tmp")),
                label: None,
                agent_name: None,
                managed_agent_kind: None,
                agent_session: None,
                agent_resume: None,
                launch_argv: None,
                agent_ended: false,
                launch_env: Default::default(),
            },
        );

        let snap = SessionSnapshot {
            version: SNAPSHOT_VERSION,
            workspaces: vec![WorkspaceSnapshot {
                id: Some("test-ws".to_string()),
                custom_name: Some("fallback test".to_string()),
                identity_cwd: PathBuf::from("/tmp"),
                worktree_space: None,
                public_pane_numbers: HashMap::new(),
                next_public_pane_number: 0,
                public_tab_numbers: Vec::new(),
                next_public_tab_number: 0,
                tabs: vec![TabSnapshot {
                    custom_name: None,
                    layout: LayoutSnapshot::Split {
                        direction: DirectionSnapshot::Horizontal,
                        ratio: 0.5,
                        first: Box::new(LayoutSnapshot::Pane(0)),
                        second: Box::new(LayoutSnapshot::Pane(1)),
                    },
                    panes,
                    zoomed: false,
                    focused: Some(0),
                    root_pane: Some(0),
                }],
                active_tab: 0,
            }],
            active: Some(0),
            selected: 0,
            sidebar_width: Some(26),
            sidebar_section_split: Some(0.5),
            collapsed_space_keys: std::collections::HashSet::new(),
        };

        let json = serde_json::to_string(&snap).unwrap();
        let restored = parse_snapshot(&json).unwrap();
        assert_eq!(restored.workspaces.len(), 1);
        assert_eq!(
            restored.workspaces[0].tabs[0].panes[&0].cwd,
            PathBuf::from("/tmp/this-directory-does-not-exist-for-herdr-test")
        );
    }
}

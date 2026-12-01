use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use ratatui::layout::Direction;
use tokio::sync::{mpsc, Notify};
use tracing::{error, warn};

use crate::detect::AgentState;
use crate::events::AppEvent;
use crate::layout::{Node, PaneId, TileLayout};
use crate::pane::{PaneLaunchEnv, PaneState};
use crate::render_signal::RenderSignal;
use crate::terminal::{TerminalId, TerminalRuntime, TerminalState};
use crate::workspace::Workspace;

use super::launch_env::restored_pairs;
use super::snapshot::{
    PaneAgentResumeSnapshot, PaneAgentSessionSnapshot, PaneHistorySnapshot, TabHistorySnapshot,
    WorkspaceHistorySnapshot,
};
use super::{
    DirectionSnapshot, LayoutSnapshot, SessionHistorySnapshot, SessionSnapshot, TabSnapshot,
    WorkspaceSnapshot,
};

struct AgentRestoreState<'a> {
    enabled: bool,
    resumed_sessions: &'a mut HashSet<String>,
}

struct PaneRestoreStartup<'a> {
    restore_plan: Option<crate::agent_resume::AgentResumePlan>,
    initial_history_ansi: Option<&'a str>,
    duplicate_agent_session: bool,
    reserved_agent_session: Option<String>,
}

struct RestoreRuntimeContext<'a> {
    scrollback_limit_bytes: usize,
    shell_config: crate::pane::PaneShellConfig<'a>,
    resume_agents_on_restore: bool,
    /// `[session] restore_pane_launch_env`: the launch-env names a restored pane gets back.
    launch_env_names: &'a [String],
    events: mpsc::Sender<AppEvent>,
    render_notify: Arc<Notify>,
    render_dirty: Arc<RenderSignal>,
}

type RestoredSession = (
    Vec<Workspace>,
    HashMap<TerminalId, TerminalState>,
    HashMap<TerminalId, TerminalRuntime>,
);
type RestoredWorkspace = (
    Workspace,
    Vec<TerminalState>,
    HashMap<TerminalId, TerminalRuntime>,
);
type RestoredTab = (
    crate::workspace::Tab,
    Vec<TerminalState>,
    HashMap<TerminalId, TerminalRuntime>,
    HashMap<PaneId, u32>,
);
type RestoreFailures<T> = (T, usize);

/// Restore workspaces from a snapshot. Each pane gets a fresh shell in its saved cwd. The server restores through
/// `restore_with_launch_env`; this form, which gives back no launch-env variables, is what the tests call.
#[cfg(test)]
pub fn restore(
    snapshot: &SessionSnapshot,
    history: Option<&SessionHistorySnapshot>,
    rows: u16,
    cols: u16,
    scrollback_limit_bytes: usize,
    default_shell: &str,
    shell_mode: crate::config::ShellModeConfig,
    resume_agents_on_restore: bool,
    events: mpsc::Sender<AppEvent>,
    render_notify: Arc<Notify>,
    render_dirty: Arc<RenderSignal>,
) -> RestoredSession {
    restore_with_launch_env(
        snapshot,
        history,
        rows,
        cols,
        scrollback_limit_bytes,
        default_shell,
        shell_mode,
        resume_agents_on_restore,
        &[],
        events,
        render_notify,
        render_dirty,
    )
}

/// Restore workspaces from a snapshot. Each pane gets a fresh shell in its saved cwd, and a pane that was saved with
/// launch-env variables gets back those whose names `launch_env_names` lists (`[session] restore_pane_launch_env`).
// The restore functions take one argument more than the threshold: the names the restore gives back.
#[allow(clippy::too_many_arguments)]
pub fn restore_with_launch_env(
    snapshot: &SessionSnapshot,
    history: Option<&SessionHistorySnapshot>,
    rows: u16,
    cols: u16,
    scrollback_limit_bytes: usize,
    default_shell: &str,
    shell_mode: crate::config::ShellModeConfig,
    resume_agents_on_restore: bool,
    launch_env_names: &[String],
    events: mpsc::Sender<AppEvent>,
    render_notify: Arc<Notify>,
    render_dirty: Arc<RenderSignal>,
) -> RestoredSession {
    let mut imported_panes = HashMap::new();
    restore_with_imports(
        snapshot,
        history,
        rows,
        cols,
        scrollback_limit_bytes,
        crate::pane::PaneShellConfig::new(default_shell, shell_mode),
        resume_agents_on_restore,
        launch_env_names,
        &mut imported_panes,
        events,
        render_notify,
        render_dirty,
    )
}

#[cfg(unix)]
pub fn restore_handoff(
    snapshot: &SessionSnapshot,
    scrollback_limit_bytes: usize,
    default_shell: &str,
    shell_mode: crate::config::ShellModeConfig,
    launch_env_names: &[String],
    imports: &mut HashMap<u32, crate::handoff_runtime::ImportedHandoffRuntime>,
    events: mpsc::Sender<AppEvent>,
    render_notify: Arc<Notify>,
    render_dirty: Arc<RenderSignal>,
) -> std::io::Result<RestoredSession> {
    restore_with_imports_strict(
        snapshot,
        None,
        24,
        80,
        scrollback_limit_bytes,
        crate::pane::PaneShellConfig::new(default_shell, shell_mode),
        true,
        launch_env_names,
        imports,
        events,
        render_notify,
        render_dirty,
    )
}

#[cfg(unix)]
pub fn handoff_pane_aliases(
    snapshot: &SessionSnapshot,
    workspaces: &[Workspace],
) -> HashMap<u32, PaneId> {
    let mut aliases = HashMap::new();
    for (ws_snap, workspace) in snapshot.workspaces.iter().zip(workspaces) {
        for (tab_snap, tab) in ws_snap.tabs.iter().zip(&workspace.tabs) {
            let old_ids = collect_snapshot_pane_ids(&tab_snap.layout);
            let new_ids = tab.layout.pane_ids();
            for (old_id, new_id) in old_ids.into_iter().zip(new_ids) {
                if old_id != new_id.raw() {
                    aliases.insert(old_id, new_id);
                }
            }
        }
    }
    aliases
}

#[cfg(unix)]
fn collect_snapshot_pane_ids(node: &LayoutSnapshot) -> Vec<u32> {
    let mut ids = Vec::new();
    collect_snapshot_ids_inner(node, &mut ids);
    ids
}

#[cfg(unix)]
fn collect_snapshot_ids_inner(node: &LayoutSnapshot, ids: &mut Vec<u32>) {
    match node {
        LayoutSnapshot::Pane(id) => ids.push(*id),
        LayoutSnapshot::Split { first, second, .. } => {
            collect_snapshot_ids_inner(first, ids);
            collect_snapshot_ids_inner(second, ids);
        }
    }
}

pub(super) fn migrated_public_pane_numbers_by_old_raw(
    snap: &WorkspaceSnapshot,
    next_public_pane_number: &mut usize,
) -> HashMap<u32, usize> {
    let mut public_numbers = snap.public_pane_numbers.clone();
    for tab in &snap.tabs {
        let mut pane_ids = Vec::new();
        collect_layout_snapshot_pane_ids(&tab.layout, &mut pane_ids);
        for old_raw in pane_ids {
            public_numbers.entry(old_raw).or_insert_with(|| {
                let number = *next_public_pane_number;
                *next_public_pane_number += 1;
                number
            });
        }
    }
    public_numbers
}

fn collect_layout_snapshot_pane_ids(node: &LayoutSnapshot, ids: &mut Vec<u32>) {
    match node {
        LayoutSnapshot::Pane(id) => ids.push(*id),
        LayoutSnapshot::Split { first, second, .. } => {
            collect_layout_snapshot_pane_ids(first, ids);
            collect_layout_snapshot_pane_ids(second, ids);
        }
    }
}

#[cfg(unix)]
#[allow(clippy::too_many_arguments)]
fn restore_with_imports_strict(
    snapshot: &SessionSnapshot,
    history: Option<&SessionHistorySnapshot>,
    rows: u16,
    cols: u16,
    scrollback_limit_bytes: usize,
    shell_config: crate::pane::PaneShellConfig<'_>,
    resume_agents_on_restore: bool,
    launch_env_names: &[String],
    imported_panes: &mut HashMap<u32, crate::handoff_runtime::ImportedHandoffRuntime>,
    events: mpsc::Sender<AppEvent>,
    render_notify: Arc<Notify>,
    render_dirty: Arc<RenderSignal>,
) -> std::io::Result<RestoredSession> {
    let (restored, failed_imports) = restore_with_imports_and_failures(
        snapshot,
        history,
        rows,
        cols,
        scrollback_limit_bytes,
        shell_config,
        resume_agents_on_restore,
        launch_env_names,
        imported_panes,
        events,
        render_notify,
        render_dirty,
    );
    if failed_imports > 0 {
        return Err(std::io::Error::other(format!(
            "handoff failed to restore {failed_imports} imported pane runtime(s)"
        )));
    }
    if !imported_panes.is_empty() {
        return Err(std::io::Error::other(format!(
            "handoff import did not consume {} pane runtime(s)",
            imported_panes.len()
        )));
    }
    Ok(restored)
}

#[allow(clippy::too_many_arguments)]
fn restore_with_imports(
    snapshot: &SessionSnapshot,
    history: Option<&SessionHistorySnapshot>,
    rows: u16,
    cols: u16,
    scrollback_limit_bytes: usize,
    shell_config: crate::pane::PaneShellConfig<'_>,
    resume_agents_on_restore: bool,
    launch_env_names: &[String],
    imported_panes: &mut HashMap<u32, crate::handoff_runtime::ImportedHandoffRuntime>,
    events: mpsc::Sender<AppEvent>,
    render_notify: Arc<Notify>,
    render_dirty: Arc<RenderSignal>,
) -> RestoredSession {
    restore_with_imports_and_failures(
        snapshot,
        history,
        rows,
        cols,
        scrollback_limit_bytes,
        shell_config,
        resume_agents_on_restore,
        launch_env_names,
        imported_panes,
        events,
        render_notify,
        render_dirty,
    )
    .0
}

#[allow(clippy::too_many_arguments)]
fn restore_with_imports_and_failures(
    snapshot: &SessionSnapshot,
    history: Option<&SessionHistorySnapshot>,
    rows: u16,
    cols: u16,
    scrollback_limit_bytes: usize,
    shell_config: crate::pane::PaneShellConfig<'_>,
    resume_agents_on_restore: bool,
    launch_env_names: &[String],
    imported_panes: &mut HashMap<u32, crate::handoff_runtime::ImportedHandoffRuntime>,
    events: mpsc::Sender<AppEvent>,
    render_notify: Arc<Notify>,
    render_dirty: Arc<RenderSignal>,
) -> RestoreFailures<RestoredSession> {
    let history = history.filter(|history| {
        match super::snapshot::match_history_to_layout(history, snapshot) {
            super::snapshot::HistoryLayoutMatch::Fingerprint => true,
            super::snapshot::HistoryLayoutMatch::LegacyStructure => {
                tracing::info!(
                    "Replaying pane history written by an older herdr: it has no layout fingerprint, but its structure matches the saved session"
                );
                true
            }
            super::snapshot::HistoryLayoutMatch::Mismatch => {
                tracing::warn!("Ignoring pane history without a matching session layout");
                false
            }
        }
    });
    let mut workspaces = Vec::new();
    let mut terminals = HashMap::new();
    let mut terminal_runtimes = HashMap::new();
    let mut resumed_agent_sessions = HashSet::new();
    let mut failed_imports = 0;
    for (idx, ws_snap) in snapshot.workspaces.iter().enumerate() {
        let runtime_context = RestoreRuntimeContext {
            scrollback_limit_bytes,
            shell_config,
            resume_agents_on_restore,
            launch_env_names,
            events: events.clone(),
            render_notify: render_notify.clone(),
            render_dirty: render_dirty.clone(),
        };
        let (restored, workspace_failed_imports) = restore_workspace(
            ws_snap,
            history.and_then(|history| history.workspaces.get(idx)),
            rows,
            cols,
            &runtime_context,
            &mut resumed_agent_sessions,
            imported_panes,
        );
        failed_imports += workspace_failed_imports;
        if let Some((workspace, restored_terminals, restored_runtimes)) = restored {
            for terminal in restored_terminals {
                terminals.insert(terminal.id.clone(), terminal);
            }
            terminal_runtimes.extend(restored_runtimes);
            workspaces.push(workspace);
        }
    }
    crate::workspace::reserve_workspace_ids(&workspaces);
    ((workspaces, terminals, terminal_runtimes), failed_imports)
}

fn restore_workspace(
    snap: &WorkspaceSnapshot,
    history: Option<&WorkspaceHistorySnapshot>,
    rows: u16,
    cols: u16,
    runtime_context: &RestoreRuntimeContext<'_>,
    resumed_agent_sessions: &mut HashSet<String>,
    imported_panes: &mut HashMap<u32, crate::handoff_runtime::ImportedHandoffRuntime>,
) -> RestoreFailures<Option<RestoredWorkspace>> {
    let mut tabs = Vec::new();
    let mut terminals = Vec::new();
    let mut terminal_runtimes = HashMap::new();
    let workspace_id = snap
        .id
        .clone()
        .unwrap_or_else(crate::workspace::generate_workspace_id);
    let mut next_public_pane_number = snap
        .public_pane_numbers
        .values()
        .copied()
        .max()
        .and_then(|max| max.checked_add(1))
        .unwrap_or(1)
        .max(snap.next_public_pane_number);
    let public_pane_numbers_by_old_raw =
        migrated_public_pane_numbers_by_old_raw(snap, &mut next_public_pane_number);
    let public_pane_ids_by_old_raw: HashMap<u32, String> = public_pane_numbers_by_old_raw
        .iter()
        .map(|(old_raw, public_number)| {
            (
                *old_raw,
                format!(
                    "{}:p{}",
                    workspace_id,
                    crate::workspace::encode_public_number(*public_number)
                ),
            )
        })
        .collect();
    let mut public_pane_numbers = HashMap::new();
    let mut next_public_tab_number = snap
        .public_tab_numbers
        .iter()
        .copied()
        .max()
        .and_then(|max| max.checked_add(1))
        .unwrap_or(1)
        .max(snap.next_public_tab_number);
    let mut failed_imports = 0;

    for (idx, tab_snap) in snap.tabs.iter().enumerate() {
        let tab_number = snap.public_tab_numbers.get(idx).copied().unwrap_or(idx + 1);
        let (restored_tab, tab_failed_imports) = restore_tab(
            tab_snap,
            history.and_then(|history| history.tabs.get(idx)),
            tab_number,
            &workspace_id,
            rows,
            cols,
            runtime_context,
            resumed_agent_sessions,
            imported_panes,
            &public_pane_ids_by_old_raw,
        );
        failed_imports += tab_failed_imports;
        let Some((mut tab, restored_terminals, restored_runtimes, reverse_id_map)) = restored_tab
        else {
            continue;
        };
        if let Some(public_tab_number) = snap.public_tab_numbers.get(idx).copied() {
            tab.number = public_tab_number;
        }
        next_public_tab_number = next_public_tab_number.max(tab.number + 1);
        for pane_id in tab.layout.pane_ids() {
            let public_number = public_pane_numbers_by_old_raw
                .get(
                    &reverse_id_map
                        .get(&pane_id)
                        .copied()
                        .unwrap_or(pane_id.raw()),
                )
                .copied()
                .unwrap_or_else(|| {
                    let number = next_public_pane_number;
                    next_public_pane_number += 1;
                    number
                });
            public_pane_numbers.insert(pane_id, public_number);
            next_public_pane_number = next_public_pane_number.max(public_number + 1);
        }
        terminals.extend(restored_terminals);
        terminal_runtimes.extend(restored_runtimes);
        tabs.push(tab);
    }

    if tabs.is_empty() {
        return (None, failed_imports);
    }

    (
        Some(Workspace {
            id: workspace_id,
            custom_name: snap.custom_name.clone(),
            identity_cwd: snap.identity_cwd.clone(),
            cached_identity_cwd: snap.identity_cwd.clone(),
            // Repository metadata is optional and may block on unavailable
            // storage. The app refreshes it after restoring the session; a
            // `.herdr/settings.toml` pinned label arrives with that refresh.
            cached_auto_label: crate::workspace::fallback_label_from_cwd(&snap.identity_cwd),
            cached_auto_label_pinned: false,
            cached_git_status_key: snap.identity_cwd.clone(),
            cached_git_branch: None,
            cached_git_ahead_behind: None,
            cached_git_space: None,
            worktree_space: snap.worktree_space.clone(),
            metadata_tokens: crate::metadata_tokens::MetadataTokens::default(),
            metadata_token_sequences: HashMap::new(),
            public_pane_numbers,
            next_public_pane_number,
            next_public_tab_number,
            active_tab: snap.active_tab.min(tabs.len().saturating_sub(1)),
            tabs,
            #[cfg(test)]
            test_runtimes: HashMap::new(),
            #[cfg(test)]
            test_identity_dir: None,
        })
        .map(|workspace| (workspace, terminals, terminal_runtimes)),
        failed_imports,
    )
}

fn unavailable_restored_terminal(
    pane: Option<&super::snapshot::PaneSnapshot>,
    cwd: PathBuf,
    reason: String,
    launch_env: Vec<(String, String)>,
) -> TerminalState {
    warn!(cwd = %cwd.display(), reason = %reason, "preserving unavailable restored pane");
    let mut terminal = TerminalState::new(TerminalId::alloc(), cwd).with_launch_env(launch_env);
    terminal.restore_error = Some(reason);
    if let Some(pane) = pane {
        terminal.manual_label = pane.label.clone();
        terminal.launch_argv = pane.launch_argv.clone();
        if let Some(session) = restored_terminal_agent_session(pane.agent_session.as_ref(), false) {
            terminal.set_persisted_agent_session(session);
        }
        if let Some(resume) = saved_reported_resume(pane) {
            terminal.restore_reported_resume(reported_resume_from_snapshot(resume));
        }
        match (
            pane.agent_name.as_ref(),
            pane.managed_agent_kind
                .as_deref()
                .and_then(crate::detect::parse_canonical_agent_label),
        ) {
            (Some(name), Some(agent)) => terminal.restore_managed_agent(name.clone(), agent),
            (Some(name), None) => terminal.set_agent_name(name.clone()),
            _ => {}
        }
    }
    terminal
}

pub(crate) fn restored_worktree_space_membership(
    space: Option<crate::workspace::WorktreeSpaceMembership>,
) -> Option<crate::workspace::WorktreeSpaceMembership> {
    space.filter(|space| {
        crate::workspace::git_space_metadata(&space.checkout_path).is_none_or(|current| {
            // Discovery may find an ancestor repo, or fall back to a per-worktree
            // Git directory without objects when common-directory metadata is unreadable.
            current.checkout_key
                != crate::worktree::canonical_or_original(&space.checkout_path)
                    .display()
                    .to_string()
                || current.key == space.key
                || !std::path::Path::new(&current.key).join("objects").is_dir()
        })
    })
}

fn restore_tab(
    snap: &TabSnapshot,
    history: Option<&TabHistorySnapshot>,
    number: usize,
    workspace_id: &str,
    rows: u16,
    cols: u16,
    runtime_context: &RestoreRuntimeContext<'_>,
    resumed_agent_sessions: &mut HashSet<String>,
    imported_panes: &mut HashMap<u32, crate::handoff_runtime::ImportedHandoffRuntime>,
    public_pane_ids_by_old_raw: &HashMap<u32, String>,
) -> RestoreFailures<Option<RestoredTab>> {
    let (node, id_map) = restore_node_remapped(&snap.layout);
    let reverse_id_map: HashMap<PaneId, u32> = id_map
        .iter()
        .map(|(&old_id, &new_id)| (new_id, old_id))
        .collect();
    let pane_ids = collect_pane_ids(&node);

    let mut panes = HashMap::new();
    let mut terminals = Vec::new();
    let mut terminal_runtimes = HashMap::new();
    let mut failed_imports = 0;
    for id in &pane_ids {
        let old_id = reverse_id_map.get(id);
        let saved_pane = old_id.and_then(|old_id| snap.panes.get(old_id));
        // The launch env the pane gets back: what it was saved with, limited to the names `[session] restore_pane_launch_env`
        // lists. The terminal remembers it either way, so the next save writes it again, and so does a placeholder for a pane
        // that cannot start, as it keeps the launch command.
        let restored_env = saved_pane
            .map(|pane| restored_pairs(&pane.launch_env, runtime_context.launch_env_names))
            .unwrap_or_default();
        let saved_cwd = saved_pane
            .map(|p| p.cwd.clone())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| "/".into()));

        let cwd = saved_cwd;
        let has_import = old_id.is_some_and(|old_id| imported_panes.contains_key(old_id));
        if !has_import && !cwd.is_dir() {
            let terminal = unavailable_restored_terminal(
                saved_pane,
                cwd,
                "Saved directory is unavailable. Restore the directory and restart this session."
                    .into(),
                restored_env,
            );
            panes.insert(*id, PaneState::new(terminal.id.clone()));
            terminals.push(terminal);
            continue;
        }

        let saved_label = saved_pane.and_then(|p| p.label.clone());
        let saved_agent_name = saved_pane.and_then(|p| p.agent_name.clone());
        let saved_managed_agent = saved_pane
            .and_then(|pane| pane.managed_agent_kind.as_deref())
            .and_then(crate::detect::parse_canonical_agent_label);
        let saved_launch_argv = saved_pane.and_then(|p| p.launch_argv.clone());
        let saved_agent_session = saved_pane.and_then(|p| p.agent_session.as_ref());
        let saved_agent_resume = saved_pane.and_then(saved_reported_resume);
        let saved_history =
            old_id.and_then(|old_id| history.and_then(|history| history.panes.get(old_id)));
        let startup = {
            let mut agent_restore = AgentRestoreState {
                enabled: runtime_context.resume_agents_on_restore,
                resumed_sessions: resumed_agent_sessions,
            };
            pane_restore_startup(
                saved_agent_session,
                saved_agent_resume,
                &cwd,
                saved_history,
                saved_launch_argv.as_deref(),
                &mut agent_restore,
            )
        };
        let restored_agent_resume = saved_agent_resume
            .filter(|_| !startup.duplicate_agent_session)
            .map(reported_resume_from_snapshot);
        let restored_agent_session =
            restored_terminal_agent_session(saved_agent_session, startup.duplicate_agent_session);
        let initial_restore_agent = startup
            .restore_plan
            .as_ref()
            .and_then(|plan| crate::detect::parse_agent_label(&plan.agent));

        let old_pane_id = reverse_id_map.get(id).copied();
        let public_pane_id = old_pane_id
            .and_then(|old_id| public_pane_ids_by_old_raw.get(&old_id))
            .map(String::as_str);
        let launch_env = public_pane_id
            .map(|pane_id| {
                PaneLaunchEnv::from_extra(restored_env.clone()).with_identity(
                    workspace_id.to_string(),
                    crate::workspace::public_tab_id_for_number(workspace_id, number),
                    pane_id.to_string(),
                )
            })
            .unwrap_or_else(|| PaneLaunchEnv::from_extra(restored_env.clone()));
        let imported_runtime = old_pane_id.and_then(|old_id| imported_panes.remove(&old_id));
        let was_imported = imported_runtime.is_some();
        #[cfg(unix)]
        let handoff_agent_state = imported_runtime
            .as_ref()
            .and_then(|imported| imported.state.agent_state.clone());
        #[cfg(unix)]
        let handoff_closes_with_agent = imported_runtime
            .as_ref()
            .is_some_and(|imported| imported.state.closes_when_resumed_agent_exits);
        #[cfg(unix)]
        let handoff_agent_ended = imported_runtime
            .as_ref()
            .is_some_and(|imported| imported.state.agent_ended);
        let pending_native_agent_restore = if was_imported {
            None
        } else {
            startup.restore_plan.clone()
        };
        if let Some(plan) = pending_native_agent_restore {
            let terminal_id = TerminalId::alloc();
            let mut terminal = TerminalState::new(terminal_id.clone(), cwd.clone())
                .with_pending_agent_resume_plan(plan)
                .with_launch_env(restored_env);
            // Carry the original launch command forward so replayed flags survive
            // repeated restarts. Native resume does not enable handoff respawn.
            if let Some(argv) = saved_launch_argv.clone() {
                terminal = terminal.with_launch_argv(argv);
            }
            if let Some(label) = saved_label {
                terminal.set_manual_label(label);
            }
            if let Some(session) = restored_agent_session {
                terminal.set_persisted_agent_session(session);
            }
            if let Some(resume) = restored_agent_resume {
                terminal.restore_reported_resume(resume);
            }
            match (saved_agent_name, saved_managed_agent) {
                (Some(agent_name), Some(agent)) => {
                    terminal.restore_managed_agent(agent_name, agent)
                }
                (Some(_), None) => {}
                (None, _) => {}
            }
            if let Some(agent) = initial_restore_agent {
                let _ = terminal.set_detected_state_with_screen_signals_at(
                    Some(agent),
                    AgentState::Idle,
                    false,
                    false,
                    false,
                    false,
                    std::time::Instant::now(),
                );
            }
            panes.insert(*id, PaneState::new(terminal_id));
            terminals.push(terminal);
            continue;
        }

        #[cfg(not(unix))]
        if imported_runtime.is_some() {
            failed_imports += 1;
            continue;
        }

        let runtime_result = {
            #[cfg(unix)]
            if let Some(imported) = imported_runtime {
                TerminalRuntime::from_handoff_fd(
                    crate::handoff_runtime::ImportedHandoffRuntime {
                        master_fd: imported.master_fd,
                        state: imported.state.with_pane_id(*id),
                    },
                    runtime_context.scrollback_limit_bytes,
                    crate::terminal_theme::TerminalTheme::default(),
                    None,
                    runtime_context.events.clone(),
                    runtime_context.render_notify.clone(),
                    runtime_context.render_dirty.clone(),
                )
            } else {
                TerminalRuntime::spawn_with_initial_history(
                    *id,
                    rows,
                    cols,
                    cwd.clone(),
                    runtime_context.scrollback_limit_bytes,
                    crate::terminal_theme::TerminalTheme::default(),
                    None,
                    runtime_context.shell_config,
                    &launch_env,
                    startup.initial_history_ansi,
                    runtime_context.events.clone(),
                    runtime_context.render_notify.clone(),
                    runtime_context.render_dirty.clone(),
                )
            }

            #[cfg(not(unix))]
            {
                TerminalRuntime::spawn_with_initial_history(
                    *id,
                    rows,
                    cols,
                    cwd.clone(),
                    runtime_context.scrollback_limit_bytes,
                    crate::terminal_theme::TerminalTheme::default(),
                    None,
                    runtime_context.shell_config,
                    &launch_env,
                    startup.initial_history_ansi,
                    runtime_context.events.clone(),
                    runtime_context.render_notify.clone(),
                    runtime_context.render_dirty.clone(),
                )
            }
        };

        match runtime_result {
            Ok(runtime) => {
                let terminal_id = TerminalId::alloc();
                let mut terminal = TerminalState::new(terminal_id.clone(), cwd.clone())
                    .with_launch_env(restored_env);
                if was_imported {
                    if let Some(argv) = saved_launch_argv {
                        terminal = terminal.with_launch_argv(argv);
                        // A pane the old server typed `<agent> && exit` into must end with its agent: a fresh shell in its
                        // place would keep the pane open as the idle shell the setting exists to remove.
                        #[cfg(unix)]
                        let closes_with_agent = handoff_closes_with_agent;
                        #[cfg(not(unix))]
                        let closes_with_agent = false;
                        if !closes_with_agent {
                            terminal = terminal.with_respawn_shell_on_exit();
                        }
                    }
                }
                if let Some(label) = saved_label {
                    terminal.set_manual_label(label);
                }
                if let Some(session) = restored_agent_session {
                    terminal.set_persisted_agent_session(session);
                }
                if let Some(resume) = restored_agent_resume {
                    terminal.restore_reported_resume(resume);
                }
                match (saved_agent_name, saved_managed_agent) {
                    (Some(agent_name), Some(agent)) if was_imported => {
                        terminal.restore_managed_agent(agent_name, agent)
                    }
                    (Some(_), Some(_)) => {}
                    (Some(agent_name), None) if was_imported => terminal.set_agent_name(agent_name),
                    (Some(_), None) => {}
                    (None, _) => {}
                }
                if let Some(agent) = initial_restore_agent {
                    let _ = terminal.set_detected_state_with_screen_signals_at(
                        Some(agent),
                        AgentState::Idle,
                        false,
                        false,
                        false,
                        false,
                        std::time::Instant::now(),
                    );
                }
                #[cfg(unix)]
                if let Some(agent_state) = handoff_agent_state {
                    terminal.restore_handoff_agent_state(agent_state);
                }
                // The old server typed the exit into this shell: it is still on the shell's command line.
                #[cfg(unix)]
                if handoff_closes_with_agent {
                    terminal.closes_when_resumed_agent_exits = true;
                }
                // The old server saw this pane's agent end and its shell is idle: the new server still saves it as a leftover.
                #[cfg(unix)]
                if handoff_agent_ended {
                    terminal.shell_leftover = crate::terminal::state::ShellLeftover::AgentEnded;
                }
                panes.insert(*id, PaneState::new(terminal_id.clone()));
                terminal_runtimes.insert(terminal_id, runtime);
                terminals.push(terminal);
            }
            Err(e) => {
                if let Some(key) = startup.reserved_agent_session.as_deref() {
                    resumed_agent_sessions.remove(key);
                }
                if was_imported {
                    failed_imports += 1;
                    error!(
                        tab = ?snap.custom_name,
                        pane_id = id.raw(),
                        err = %e,
                        "failed to restore imported pane"
                    );
                }
                error!(
                    tab = ?snap.custom_name,
                    pane_id = id.raw(),
                    err = %e,
                    "failed to restore pane"
                );
                if !was_imported {
                    let terminal = unavailable_restored_terminal(
                        saved_pane, cwd,
                        format!("Could not start the saved shell: {e}. Fix the shell configuration and restart this session."),
                        restored_env,
                    );
                    panes.insert(*id, PaneState::new(terminal.id.clone()));
                    terminals.push(terminal);
                }
            }
        }
    }

    if panes.is_empty() {
        warn!(
            tab = ?snap.custom_name,
            "no panes could be restored for tab, dropping it"
        );
        return (None, failed_imports);
    }

    let surviving: HashSet<PaneId> = panes.keys().copied().collect();
    let Some(node) = prune_restored_node(node, &surviving) else {
        warn!(
            tab = ?snap.custom_name,
            "restored tab lost all panes after pruning missing layout nodes"
        );
        return (None, failed_imports);
    };
    let pane_ids = collect_pane_ids(&node);
    let Some(focus) = resolve_restored_pane(snap.focused, &id_map, &surviving, &pane_ids) else {
        return (None, failed_imports);
    };
    let Some(root_pane) = resolve_restored_pane(snap.root_pane, &id_map, &surviving, &pane_ids)
    else {
        return (None, failed_imports);
    };
    let layout = TileLayout::from_saved(node, focus);

    (
        Some((
            crate::workspace::Tab {
                custom_name: snap.custom_name.clone(),
                number,
                root_pane,
                layout,
                panes,
                #[cfg(test)]
                runtimes: HashMap::new(),
                zoomed: snap.zoomed,
                events: runtime_context.events.clone(),
                render_notify: runtime_context.render_notify.clone(),
                render_dirty: runtime_context.render_dirty.clone(),
            },
            terminals,
            terminal_runtimes,
            reverse_id_map,
        )),
        failed_imports,
    )
}

fn pane_restore_startup<'a>(
    session: Option<&PaneAgentSessionSnapshot>,
    reported_resume: Option<&PaneAgentResumeSnapshot>,
    cwd: &std::path::Path,
    history: Option<&'a PaneHistorySnapshot>,
    launch_argv: Option<&[String]>,
    agent_restore: &mut AgentRestoreState<'_>,
) -> PaneRestoreStartup<'a> {
    // Native agent resume owns the conversation history. If a pane has a
    // resumable agent session and resume is enabled, do not replay saved pane
    // presentation history into that terminal, even when this pane is a
    // duplicate suppressed by session de-duplication.
    let restore_plan = if !agent_restore.enabled {
        None
    } else if let Some(resume) = reported_resume {
        // A command the agent reported itself wins over everything the server can rebuild.
        Some(reported_resume_from_snapshot(resume).plan(cwd))
    } else {
        session.and_then(|session| restore_plan_for_snapshot(session, true, launch_argv))
    };
    let has_native_agent_restore = restore_plan.is_some();
    // Reserve before spawning so later panes in the same restore pass cannot
    // launch the same native agent session. The caller rolls this reservation
    // back if runtime spawn fails before any agent process is started.
    let mut reserved_agent_session = None;
    let duplicate_agent_session = restore_plan.as_ref().is_some_and(|plan| {
        if agent_restore
            .resumed_sessions
            .insert(plan.dedupe_key.clone())
        {
            reserved_agent_session = Some(plan.dedupe_key.clone());
            false
        } else {
            true
        }
    });
    let restore_plan = if duplicate_agent_session {
        None
    } else {
        restore_plan
    };

    PaneRestoreStartup {
        restore_plan,
        initial_history_ansi: if has_native_agent_restore {
            None
        } else {
            history.map(|history| history.ansi.as_str())
        },
        duplicate_agent_session,
        reserved_agent_session,
    }
}

fn saved_reported_resume(pane: &super::snapshot::PaneSnapshot) -> Option<&PaneAgentResumeSnapshot> {
    pane.agent_resume
        .as_ref()
        .filter(|resume| crate::agent_resume::validate_resume_argv(&resume.argv).is_ok())
}

fn reported_resume_from_snapshot(
    resume: &PaneAgentResumeSnapshot,
) -> crate::agent_resume::ReportedAgentResume {
    crate::agent_resume::ReportedAgentResume {
        source: resume.source.clone(),
        agent: resume.agent.clone(),
        argv: resume.argv.clone(),
    }
}

fn restore_plan_for_snapshot(
    session: &PaneAgentSessionSnapshot,
    resume_agents_on_restore: bool,
    launch_argv: Option<&[String]>,
) -> Option<crate::agent_resume::AgentResumePlan> {
    if !resume_agents_on_restore {
        return None;
    }
    let persisted = persisted_agent_session_from_snapshot(session)?;
    crate::agent_resume::plan_replaying_launch_argv(
        &session.source,
        &session.agent,
        &persisted.session_ref,
        launch_argv,
    )
}

fn persisted_agent_session_from_snapshot(
    session: &PaneAgentSessionSnapshot,
) -> Option<crate::agent_resume::PersistedAgentSession> {
    crate::agent_resume::session_ref_from_snapshot(
        &session.source,
        &session.agent,
        session.kind,
        &session.value,
    )
}

fn restored_terminal_agent_session(
    session: Option<&PaneAgentSessionSnapshot>,
    duplicate_agent_session: bool,
) -> Option<crate::agent_resume::PersistedAgentSession> {
    if duplicate_agent_session {
        return None;
    }
    session.and_then(persisted_agent_session_from_snapshot)
}

#[cfg(test)]
fn take_restore_plan_for_snapshot(
    session: &PaneAgentSessionSnapshot,
    resume_agents_on_restore: bool,
    launch_argv: Option<&[String]>,
    resumed_agent_sessions: &mut HashSet<String>,
) -> Option<crate::agent_resume::AgentResumePlan> {
    restore_plan_for_snapshot(session, resume_agents_on_restore, launch_argv)
        .filter(|plan| resumed_agent_sessions.insert(plan.dedupe_key.clone()))
}

pub(super) fn prune_restored_node(node: Node, surviving: &HashSet<PaneId>) -> Option<Node> {
    match node {
        Node::Pane(id) => surviving.contains(&id).then_some(Node::Pane(id)),
        Node::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            let first = prune_restored_node(*first, surviving);
            let second = prune_restored_node(*second, surviving);
            match (first, second) {
                (Some(first), Some(second)) => Some(Node::Split {
                    direction,
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (Some(remaining), None) | (None, Some(remaining)) => Some(remaining),
                (None, None) => None,
            }
        }
    }
}

pub(super) fn resolve_restored_pane(
    saved_old_id: Option<u32>,
    id_map: &HashMap<u32, PaneId>,
    surviving: &HashSet<PaneId>,
    pane_ids: &[PaneId],
) -> Option<PaneId> {
    saved_old_id
        .and_then(|old_id| id_map.get(&old_id).copied())
        .filter(|pane_id| surviving.contains(pane_id))
        .or_else(|| pane_ids.first().copied())
}

/// Restore a layout tree, remapping every pane ID to a fresh globally unique one.
/// Returns the new tree and a map of old_raw_id → new PaneId.
pub(super) fn restore_node_remapped(snap: &LayoutSnapshot) -> (Node, HashMap<u32, PaneId>) {
    let mut id_map = HashMap::new();
    let node = remap_inner(snap, &mut id_map);
    (node, id_map)
}

fn remap_inner(snap: &LayoutSnapshot, id_map: &mut HashMap<u32, PaneId>) -> Node {
    match snap {
        LayoutSnapshot::Pane(old_id) => {
            let new_id = PaneId::alloc();
            id_map.insert(*old_id, new_id);
            Node::Pane(new_id)
        }
        LayoutSnapshot::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            let first_node = remap_inner(first, id_map);
            let second_node = remap_inner(second, id_map);
            let dir = match direction {
                DirectionSnapshot::Horizontal => Direction::Horizontal,
                DirectionSnapshot::Vertical => Direction::Vertical,
            };
            Node::Split {
                direction: dir,
                ratio: *ratio,
                first: Box::new(first_node),
                second: Box::new(second_node),
            }
        }
    }
}

pub(super) fn collect_pane_ids(node: &Node) -> Vec<PaneId> {
    let mut ids = Vec::new();
    collect_ids_inner(node, &mut ids);
    ids
}

fn collect_ids_inner(node: &Node, ids: &mut Vec<PaneId>) {
    match node {
        Node::Pane(id) => ids.push(*id),
        Node::Split { first, second, .. } => {
            collect_ids_inner(first, ids);
            collect_ids_inner(second, ids);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_session_path(name: &str) -> String {
        std::env::current_dir()
            .unwrap()
            .join(name)
            .display()
            .to_string()
    }

    #[cfg(windows)]
    fn test_restore_shell() -> &'static str {
        "C:\\Windows\\System32\\whoami.exe"
    }

    #[cfg(not(windows))]
    fn test_restore_shell() -> &'static str {
        "/bin/sh"
    }

    #[test]
    fn capture_and_restore_node_round_trip() {
        let node = Node::Split {
            direction: Direction::Horizontal,
            ratio: 0.5,
            first: Box::new(Node::Pane(PaneId::from_raw(0))),
            second: Box::new(Node::Split {
                direction: Direction::Vertical,
                ratio: 0.3,
                first: Box::new(Node::Pane(PaneId::from_raw(1))),
                second: Box::new(Node::Pane(PaneId::from_raw(2))),
            }),
        };

        let snap = super::super::snapshot::capture_node(&node);
        let (restored, id_map) = restore_node_remapped(&snap);

        assert_eq!(id_map.len(), 3);
        let ids = collect_pane_ids(&restored);
        assert_eq!(ids.len(), 3);
        let unique: std::collections::HashSet<u32> = ids.iter().map(|id| id.raw()).collect();
        assert_eq!(unique.len(), 3);
    }

    #[test]
    fn prune_restored_node_collapses_missing_branch() {
        let keep = PaneId::from_raw(11);
        let missing = PaneId::from_raw(12);
        let node = Node::Split {
            direction: Direction::Horizontal,
            ratio: 0.5,
            first: Box::new(Node::Pane(keep)),
            second: Box::new(Node::Pane(missing)),
        };
        let surviving = std::collections::HashSet::from([keep]);

        let pruned = prune_restored_node(node, &surviving).expect("remaining pane should survive");

        assert!(matches!(pruned, Node::Pane(id) if id == keep));
    }

    #[test]
    fn resolve_restored_pane_prefers_surviving_saved_id_and_falls_back_to_first_remaining() {
        let first = PaneId::from_raw(21);
        let second = PaneId::from_raw(22);
        let id_map = HashMap::from([(0_u32, first), (1_u32, second)]);
        let surviving = std::collections::HashSet::from([first]);
        let pane_ids = vec![first];

        assert_eq!(
            resolve_restored_pane(Some(0), &id_map, &surviving, &pane_ids),
            Some(first)
        );
        assert_eq!(
            resolve_restored_pane(Some(1), &id_map, &surviving, &pane_ids),
            Some(first)
        );
    }

    #[test]
    fn restored_worktree_space_membership_preserves_unavailable_checkout_and_rejects_replacement() {
        let root = std::env::temp_dir().join(format!(
            "herdr-restored-worktree-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join(".git/objects")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let ancestor = crate::workspace::git_space_metadata(&root).unwrap();
        let checkout = root.join("checkout");
        let membership = crate::workspace::WorktreeSpaceMembership {
            key: "original-repo-key".into(),
            label: "herdr".into(),
            repo_root: root.join("original-repo"),
            checkout_path: checkout.clone(),
            is_linked_worktree: true,
        };

        // Missing and leftover directories may discover an unrelated ancestor repo.
        assert_eq!(
            restored_worktree_space_membership(Some(membership.clone())),
            Some(membership.clone())
        );
        std::fs::create_dir_all(&checkout).unwrap();
        assert_eq!(
            restored_worktree_space_membership(Some(membership.clone())),
            Some(membership.clone())
        );

        // A real repository at the saved checkout path can prove replacement.
        std::fs::create_dir_all(checkout.join(".git/objects")).unwrap();
        std::fs::write(checkout.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(
            restored_worktree_space_membership(Some(membership.clone())),
            None
        );
        let current = crate::workspace::git_space_metadata(&checkout).unwrap();
        assert_ne!(current.key, ancestor.key);
        let matching = crate::workspace::WorktreeSpaceMembership {
            key: current.key,
            ..membership.clone()
        };
        assert_eq!(
            restored_worktree_space_membership(Some(matching.clone())),
            Some(matching)
        );

        // Partial linked-worktree metadata is not evidence of replacement.
        std::fs::remove_dir_all(checkout.join(".git")).unwrap();
        let git_dir = root.join(".git/worktrees/restored");
        std::fs::create_dir_all(&git_dir).unwrap();
        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(
            checkout.join(".git"),
            format!("gitdir: {}\n", git_dir.display()),
        )
        .unwrap();
        let linked = crate::workspace::WorktreeSpaceMembership {
            key: ancestor.key,
            ..membership.clone()
        };
        assert_eq!(
            restored_worktree_space_membership(Some(linked.clone())),
            Some(linked)
        );
        std::fs::remove_dir_all(root).unwrap();
        assert!(crate::workspace::git_space_metadata(&checkout).is_none());
        assert_eq!(
            restored_worktree_space_membership(Some(membership.clone())),
            Some(membership)
        );
    }

    #[test]
    fn restore_plan_respects_opt_in_and_allowlist() {
        let pi_session_path = test_session_path("pi-session.jsonl");
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: pi_session_path.clone(),
        };

        assert!(restore_plan_for_snapshot(&session, false, None).is_none());
        assert_eq!(
            restore_plan_for_snapshot(&session, true, None)
                .unwrap()
                .argv,
            vec!["pi", "--session", pi_session_path.as_str()]
        );

        let unsupported_path = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:claude".into(),
            agent: "claude".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: test_session_path("claude-session"),
        };
        assert!(restore_plan_for_snapshot(&unsupported_path, true, None).is_none());
    }

    #[test]
    fn pending_pi_resume_uses_current_program_after_custom_to_custom_reload() {
        let pi_session_path = test_session_path("pi-custom-to-custom.jsonl");
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: pi_session_path.clone(),
        };

        let pending = restore_plan_for_snapshot(&session, true, None).unwrap();
        assert_eq!(
            pending.argv,
            vec!["pi", "--session", pi_session_path.as_str()],
            "restore must keep the pending plan canonical"
        );

        assert_eq!(
            pending.clone().with_pi_program("custom-pi").argv,
            vec!["custom-pi", "--session", pi_session_path.as_str()],
            "the startup custom program would apply at launch time"
        );
        assert_eq!(
            pending.with_pi_program("bakery").argv,
            vec!["bakery", "--session", pi_session_path.as_str()],
            "deferred launch must instead apply the current reloaded program"
        );
    }

    #[test]
    fn pending_pi_resume_uses_current_program_after_custom_to_pi_reload() {
        let pi_session_path = test_session_path("pi-custom-to-pi.jsonl");
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: pi_session_path.clone(),
        };

        let pending = restore_plan_for_snapshot(&session, true, None).unwrap();
        assert_eq!(
            pending.argv,
            vec!["pi", "--session", pi_session_path.as_str()],
            "restore must not bake the startup program into a pending plan"
        );
        assert_eq!(
            pending.clone().with_pi_program("custom-pi").argv,
            vec!["custom-pi", "--session", pi_session_path.as_str()],
            "the startup custom program would apply at launch time"
        );
        assert_eq!(
            pending.with_pi_program("pi").argv,
            vec!["pi", "--session", pi_session_path.as_str()],
            "reloading back to pi must launch the canonical program"
        );
    }

    #[test]
    fn restore_plan_selection_suppresses_duplicates() {
        let pi_session_path = test_session_path("pi-session.jsonl");
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: pi_session_path.clone(),
        };
        let mut resumed = HashSet::new();

        assert!(take_restore_plan_for_snapshot(&session, false, None, &mut resumed).is_none());
        assert!(resumed.is_empty());

        let first = take_restore_plan_for_snapshot(&session, true, None, &mut resumed)
            .expect("first restore should get a plan");
        assert_eq!(
            first.argv,
            vec!["pi", "--session", pi_session_path.as_str()]
        );
        assert!(take_restore_plan_for_snapshot(&session, true, None, &mut resumed).is_none());
    }

    #[test]
    fn pane_restore_startup_suppresses_history_for_native_agent_resume() {
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: test_session_path("pi-session.jsonl"),
        };
        let history = super::super::snapshot::PaneHistorySnapshot {
            ansi: "RESTORED_HISTORY\r\n".into(),
            lines: 1,
        };
        let mut resumed = HashSet::new();
        let mut agent_restore = AgentRestoreState {
            enabled: true,
            resumed_sessions: &mut resumed,
        };

        let startup = pane_restore_startup(
            Some(&session),
            None,
            std::path::Path::new("/a"),
            Some(&history),
            None,
            &mut agent_restore,
        );

        assert!(startup.restore_plan.is_some());
        assert!(startup.initial_history_ansi.is_none());
        assert!(!startup.duplicate_agent_session);
    }

    #[test]
    fn pane_restore_startup_suppresses_history_for_duplicate_native_agent_session() {
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: test_session_path("pi-session.jsonl"),
        };
        let history = super::super::snapshot::PaneHistorySnapshot {
            ansi: "RESTORED_HISTORY\r\n".into(),
            lines: 1,
        };
        let mut resumed = HashSet::new();
        let mut agent_restore = AgentRestoreState {
            enabled: true,
            resumed_sessions: &mut resumed,
        };

        let first = pane_restore_startup(
            Some(&session),
            None,
            std::path::Path::new("/a"),
            Some(&history),
            None,
            &mut agent_restore,
        );
        let duplicate = pane_restore_startup(
            Some(&session),
            None,
            std::path::Path::new("/a"),
            Some(&history),
            None,
            &mut agent_restore,
        );

        assert!(first.restore_plan.is_some());
        assert!(first.initial_history_ansi.is_none());
        assert!(duplicate.restore_plan.is_none());
        assert!(duplicate.initial_history_ansi.is_none());
        assert!(duplicate.duplicate_agent_session);
    }

    #[test]
    fn pane_restore_startup_prefers_reported_resume_argv() {
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: test_session_path("pi-session.jsonl"),
        };
        let resume = super::super::snapshot::PaneAgentResumeSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            argv: vec![
                "pi".into(),
                "--continue".into(),
                "--model".into(),
                "m".into(),
            ],
        };
        let history = super::super::snapshot::PaneHistorySnapshot {
            ansi: "RESTORED_HISTORY\r\n".into(),
            lines: 1,
        };
        let mut resumed = HashSet::new();
        let mut agent_restore = AgentRestoreState {
            enabled: true,
            resumed_sessions: &mut resumed,
        };

        let project_a = std::path::Path::new("/project-a");
        let project_b = std::path::Path::new("/project-b");
        let startup = pane_restore_startup(
            Some(&session),
            Some(&resume),
            project_a,
            Some(&history),
            None,
            &mut agent_restore,
        );
        let plan = startup.restore_plan.expect("reported resume plan");
        assert_eq!(plan.agent, "pi");
        assert_eq!(plan.argv, resume.argv);
        assert!(startup.initial_history_ansi.is_none());

        let custom = super::super::snapshot::PaneAgentResumeSnapshot {
            source: "prime-agent".into(),
            agent: "prime-agent".into(),
            argv: vec!["prime-agent".into(), "--continue".into()],
        };
        let first = pane_restore_startup(
            None,
            Some(&custom),
            project_a,
            None,
            None,
            &mut agent_restore,
        );
        assert_eq!(first.restore_plan.unwrap().argv, custom.argv);
        let other_project = pane_restore_startup(
            None,
            Some(&custom),
            project_b,
            None,
            None,
            &mut agent_restore,
        );
        assert!(other_project.restore_plan.is_some());
        let duplicate = pane_restore_startup(
            None,
            Some(&custom),
            project_a,
            None,
            None,
            &mut agent_restore,
        );
        assert!(duplicate.restore_plan.is_none());
        assert!(duplicate.duplicate_agent_session);

        let mut resumed = HashSet::new();
        let mut disabled = AgentRestoreState {
            enabled: false,
            resumed_sessions: &mut resumed,
        };
        let startup = pane_restore_startup(
            None,
            Some(&custom),
            project_a,
            Some(&history),
            None,
            &mut disabled,
        );
        assert!(startup.restore_plan.is_none());
        assert_eq!(startup.initial_history_ansi, Some("RESTORED_HISTORY\r\n"));
    }

    #[test]
    fn pane_restore_startup_keeps_history_without_native_agent_resume() {
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: test_session_path("pi-session.jsonl"),
        };
        let history = super::super::snapshot::PaneHistorySnapshot {
            ansi: "RESTORED_HISTORY\r\n".into(),
            lines: 1,
        };
        let mut resumed = HashSet::new();
        let mut agent_restore = AgentRestoreState {
            enabled: false,
            resumed_sessions: &mut resumed,
        };

        let startup = pane_restore_startup(
            Some(&session),
            None,
            std::path::Path::new("/a"),
            Some(&history),
            None,
            &mut agent_restore,
        );

        assert!(startup.restore_plan.is_none());
        assert_eq!(startup.initial_history_ansi, Some("RESTORED_HISTORY\r\n"));
        assert!(!startup.duplicate_agent_session);
        assert!(resumed.is_empty());
    }

    #[test]
    fn restore_rehydrates_agent_session_metadata() {
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:hermes".into(),
            agent: "hermes".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Id,
            value: "hermes-session".into(),
        };

        let preserved = restored_terminal_agent_session(Some(&session), false)
            .expect("restore should preserve metadata");
        assert_eq!(preserved.source, "herdr:hermes");
        assert_eq!(preserved.agent, "hermes");
        assert_eq!(preserved.session_ref.value, "hermes-session");
    }

    #[tokio::test]
    async fn restore_keeps_pi_program_canonical_until_deferred_launch() {
        let cwd = std::env::current_dir().unwrap();
        let pi_session_path = test_session_path("pi-configured-program-session.jsonl");
        let snapshot = SessionSnapshot {
            version: super::super::snapshot::SNAPSHOT_VERSION,
            workspaces: vec![WorkspaceSnapshot {
                id: Some("workspace".into()),
                custom_name: None,
                identity_cwd: cwd.clone(),
                worktree_space: None,
                public_pane_numbers: HashMap::new(),
                next_public_pane_number: 0,
                public_tab_numbers: Vec::new(),
                next_public_tab_number: 0,
                tabs: vec![TabSnapshot {
                    custom_name: None,
                    layout: LayoutSnapshot::Pane(0),
                    panes: HashMap::from([(
                        0,
                        super::super::snapshot::PaneSnapshot {
                            cwd,
                            label: None,
                            agent_name: None,
                            managed_agent_kind: None,
                            agent_session: Some(super::super::snapshot::PaneAgentSessionSnapshot {
                                source: "herdr:pi".into(),
                                agent: "pi".into(),
                                kind: crate::agent_resume::AgentSessionRefKind::Path,
                                value: pi_session_path.clone(),
                            }),
                            agent_resume: None,
                            launch_argv: None,
                            agent_ended: false,
                            launch_env: Default::default(),
                        },
                    )]),
                    zoomed: false,
                    focused: Some(0),
                    root_pane: Some(0),
                }],
                active_tab: 0,
            }],
            active: Some(0),
            selected: 0,
            sidebar_width: None,
            sidebar_section_split: None,
            collapsed_space_keys: Default::default(),
        };
        let (events, _event_rx) = mpsc::channel(4);

        let (_workspaces, terminals, _runtimes) = restore(
            &snapshot,
            None,
            24,
            80,
            0,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            true,
            events,
            Arc::new(Notify::new()),
            Arc::new(RenderSignal::new()),
        );

        let plan = terminals
            .values()
            .next()
            .and_then(|terminal| terminal.pending_agent_resume_plan.as_ref())
            .expect("resume-enabled pi pane should defer a resume plan");
        assert_eq!(plan.argv, vec!["pi", "--session", pi_session_path.as_str()]);
    }

    #[test]
    fn restore_does_not_rehydrate_duplicate_agent_session_metadata() {
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: test_session_path("pi-session.jsonl"),
        };
        let mut resumed = HashSet::new();
        assert!(take_restore_plan_for_snapshot(&session, true, None, &mut resumed).is_some());
        assert!(take_restore_plan_for_snapshot(&session, true, None, &mut resumed).is_none());

        assert!(restored_terminal_agent_session(Some(&session), true).is_none());
    }

    #[tokio::test]
    async fn failed_cold_restore_preserves_panes_and_saved_directories() {
        for missing_shell in [false, true] {
            let mut snapshot: SessionSnapshot = serde_json::from_str(include_str!(
                "../../tests/fixtures/session/current-herdr-session.json"
            ))
            .unwrap();
            let cwd = std::env::current_dir().unwrap();
            let missing = cwd.join("__herdr_missing_restore_directory__");
            assert!(!missing.exists());
            for workspace in &mut snapshot.workspaces {
                workspace.identity_cwd = cwd.clone();
                for tab in &mut workspace.tabs {
                    for pane in tab.panes.values_mut() {
                        pane.cwd = cwd.clone();
                    }
                }
            }
            let membership = crate::workspace::WorktreeSpaceMembership {
                key: "saved-repo-key".into(),
                label: "saved-repo".into(),
                repo_root: cwd.clone(),
                checkout_path: missing.clone(),
                is_linked_worktree: true,
            };
            snapshot.workspaces[0].worktree_space = Some(membership.clone());
            let failed = snapshot.workspaces[0].tabs[0].panes.get_mut(&1).unwrap();
            failed.cwd = missing.clone();
            failed.label = Some("keep my pane".into());
            failed.agent_session = Some(super::super::snapshot::PaneAgentSessionSnapshot {
                source: "herdr:opencode".into(),
                agent: "opencode".into(),
                kind: crate::agent_resume::AgentSessionRefKind::Id,
                value: "keep-my-session".into(),
            });
            let (events, _rx) = mpsc::channel(32);
            let (workspaces, terminals, runtimes) = restore(
                &snapshot,
                None,
                24,
                80,
                0,
                if missing_shell {
                    "__herdr_missing_restore_shell__"
                } else {
                    test_restore_shell()
                },
                crate::config::ShellModeConfig::NonLogin,
                false,
                events,
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            );
            let runtimes = crate::terminal::TerminalRuntimeRegistry::from(runtimes);
            let captured = crate::persist::capture(&workspaces, &terminals, &runtimes, Some(0), 0);
            assert_eq!(
                captured.workspaces.len(),
                2,
                "a launch failure must not delete a workspace"
            );
            assert_eq!(captured.workspaces[0].tabs.len(), 2);
            assert_eq!(
                captured.workspaces[0].worktree_space,
                Some(membership),
                "an unavailable checkout must retain its saved repository group across restart"
            );
            let pane = captured.workspaces[0].tabs[0]
                .panes
                .values()
                .next()
                .unwrap();
            assert_eq!(
                pane.cwd, missing,
                "fallback cwd must not replace saved intent"
            );
            assert_eq!(pane.label.as_deref(), Some("keep my pane"));
            assert_eq!(
                pane.agent_session.as_ref().unwrap().value,
                "keep-my-session"
            );
            let root = workspaces[0].tabs[0].root_pane;
            let terminal_id = workspaces[0].tabs[0].terminal_id(root).unwrap();
            assert!(
                runtimes.get(terminal_id).is_none(),
                "do not open a replacement shell elsewhere"
            );
            let healthy = workspaces[1].tabs[0]
                .terminal_id(workspaces[1].tabs[0].root_pane)
                .unwrap();
            assert_eq!(runtimes.get(healthy).is_some(), !missing_shell);
            assert!(terminals[terminal_id].restore_error.is_some());
            let mut state = crate::app::AppState::test_new();
            state.workspaces = workspaces;
            state.terminals = terminals;
            state.active = Some(0);
            state.assert_invariants_for_test();
        }
    }

    #[tokio::test]
    async fn restore_carries_persisted_agent_session_metadata() {
        let cwd = std::env::current_dir().unwrap();
        let snapshot = SessionSnapshot {
            version: super::super::snapshot::SNAPSHOT_VERSION,
            workspaces: vec![WorkspaceSnapshot {
                id: Some("workspace".into()),
                custom_name: None,
                identity_cwd: cwd.clone(),
                worktree_space: None,
                public_pane_numbers: HashMap::new(),
                next_public_pane_number: 0,
                public_tab_numbers: Vec::new(),
                next_public_tab_number: 0,
                tabs: vec![TabSnapshot {
                    custom_name: None,
                    layout: LayoutSnapshot::Pane(0),
                    panes: HashMap::from([(
                        0,
                        super::super::snapshot::PaneSnapshot {
                            cwd,
                            label: Some("reviewer".into()),
                            agent_name: Some("reviewer".into()),
                            managed_agent_kind: Some("opencode".into()),
                            agent_session: Some(super::super::snapshot::PaneAgentSessionSnapshot {
                                source: "herdr:opencode".into(),
                                agent: "opencode".into(),
                                kind: crate::agent_resume::AgentSessionRefKind::Id,
                                value: "opencode-session".into(),
                            }),
                            agent_resume: None,
                            launch_argv: None,
                            agent_ended: false,
                            launch_env: Default::default(),
                        },
                    )]),
                    zoomed: false,
                    focused: Some(0),
                    root_pane: Some(0),
                }],
                active_tab: 0,
            }],
            active: Some(0),
            selected: 0,
            sidebar_width: None,
            sidebar_section_split: None,
            collapsed_space_keys: Default::default(),
        };
        let (events, _event_rx) = mpsc::channel(4);

        let (_workspaces, terminals, _runtimes) = restore(
            &snapshot,
            None,
            24,
            80,
            0,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            false,
            events,
            Arc::new(Notify::new()),
            Arc::new(RenderSignal::new()),
        );

        let terminal = terminals
            .values()
            .next()
            .expect("restored terminal should exist");
        assert!(
            !terminal.respawn_shell_on_exit,
            "agent sessions should not use native restore lifecycle when resume_agents_on_restore is disabled"
        );
        assert_eq!(terminal.agent_name, None);
        assert_eq!(terminal.manual_label.as_deref(), Some("reviewer"));
        let session = terminal
            .persisted_agent_session
            .as_ref()
            .expect("persisted agent session should survive restore");
        assert_eq!(session.source, "herdr:opencode");
        assert_eq!(session.agent, "opencode");
        assert_eq!(session.session_ref.value, "opencode-session");
    }

    #[tokio::test]
    async fn restore_preserves_public_id_mapping_after_pane_id_remap() {
        let cwd = std::env::current_dir().unwrap();
        let snapshot = SessionSnapshot {
            version: super::super::snapshot::SNAPSHOT_VERSION,
            workspaces: vec![WorkspaceSnapshot {
                id: Some("w1".into()),
                custom_name: None,
                identity_cwd: cwd.clone(),
                worktree_space: None,
                public_pane_numbers: HashMap::from([(10, 1), (20, 3)]),
                next_public_pane_number: 4,
                public_tab_numbers: vec![5],
                next_public_tab_number: 6,
                tabs: vec![TabSnapshot {
                    custom_name: None,
                    layout: LayoutSnapshot::Split {
                        direction: super::super::snapshot::DirectionSnapshot::Horizontal,
                        ratio: 0.5,
                        first: Box::new(LayoutSnapshot::Pane(10)),
                        second: Box::new(LayoutSnapshot::Pane(20)),
                    },
                    panes: HashMap::from([
                        (
                            10,
                            super::super::snapshot::PaneSnapshot {
                                cwd: cwd.clone(),
                                label: None,
                                agent_name: None,
                                managed_agent_kind: None,
                                agent_session: None,
                                agent_resume: None,
                                launch_argv: None,
                                agent_ended: false,
                                launch_env: Default::default(),
                            },
                        ),
                        (
                            20,
                            super::super::snapshot::PaneSnapshot {
                                cwd: cwd.clone(),
                                label: None,
                                agent_name: None,
                                managed_agent_kind: None,
                                agent_session: None,
                                agent_resume: None,
                                launch_argv: None,
                                agent_ended: false,
                                launch_env: Default::default(),
                            },
                        ),
                    ]),
                    zoomed: false,
                    focused: Some(10),
                    root_pane: Some(10),
                }],
                active_tab: 0,
            }],
            active: Some(0),
            selected: 0,
            sidebar_width: None,
            sidebar_section_split: None,
            collapsed_space_keys: Default::default(),
        };
        let (events, _event_rx) = mpsc::channel(4);

        let (workspaces, _terminals, _runtimes) = restore(
            &snapshot,
            None,
            24,
            80,
            0,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            false,
            events,
            Arc::new(Notify::new()),
            Arc::new(RenderSignal::new()),
        );

        let workspace = workspaces.first().expect("workspace should restore");
        let mut public_numbers: Vec<_> = workspace.public_pane_numbers.values().copied().collect();
        public_numbers.sort_unstable();
        assert_eq!(public_numbers, vec![1, 3]);
        assert_eq!(workspace.next_public_pane_number, 4);
        assert_eq!(workspace.tabs[0].number, 5);
        assert_eq!(workspace.next_public_tab_number, 6);
    }

    #[tokio::test]
    async fn cold_restore_with_gapped_public_tab_numbers_drops_unmanaged_agent_name() {
        let cwd = std::env::current_dir().unwrap();
        let pane_snap = |id: &str| {
            (
                id.parse::<u32>().unwrap(),
                super::super::snapshot::PaneSnapshot {
                    cwd: cwd.clone(),
                    label: None,
                    agent_name: None,
                    managed_agent_kind: None,
                    agent_session: None,
                    agent_resume: None,
                    launch_argv: None,
                    agent_ended: false,
                    launch_env: Default::default(),
                },
            )
        };
        let final_pane = super::super::snapshot::PaneSnapshot {
            cwd: cwd.clone(),
            label: Some("planner".into()),
            agent_name: Some("planner".into()),
            managed_agent_kind: None,
            agent_session: Some(super::super::snapshot::PaneAgentSessionSnapshot {
                source: "herdr:codex".into(),
                agent: "codex".into(),
                kind: crate::agent_resume::AgentSessionRefKind::Id,
                value: "codex-session".into(),
            }),
            agent_resume: None,
            launch_argv: None,
            agent_ended: false,
            launch_env: Default::default(),
        };
        let snapshot = SessionSnapshot {
            version: super::super::snapshot::SNAPSHOT_VERSION,
            workspaces: vec![WorkspaceSnapshot {
                id: Some("w1".into()),
                custom_name: None,
                identity_cwd: cwd.clone(),
                worktree_space: None,
                public_pane_numbers: HashMap::from([(10, 1), (11, 2), (12, 3), (13, 4)]),
                next_public_pane_number: 5,
                public_tab_numbers: vec![1, 3, 4, 5],
                next_public_tab_number: 6,
                tabs: vec![
                    TabSnapshot {
                        custom_name: None,
                        layout: LayoutSnapshot::Pane(10),
                        panes: HashMap::from([pane_snap("10")]),
                        zoomed: false,
                        focused: Some(10),
                        root_pane: Some(10),
                    },
                    TabSnapshot {
                        custom_name: None,
                        layout: LayoutSnapshot::Pane(11),
                        panes: HashMap::from([pane_snap("11")]),
                        zoomed: false,
                        focused: Some(11),
                        root_pane: Some(11),
                    },
                    TabSnapshot {
                        custom_name: None,
                        layout: LayoutSnapshot::Pane(12),
                        panes: HashMap::from([pane_snap("12")]),
                        zoomed: false,
                        focused: Some(12),
                        root_pane: Some(12),
                    },
                    TabSnapshot {
                        custom_name: None,
                        layout: LayoutSnapshot::Pane(13),
                        panes: HashMap::from([(13, final_pane)]),
                        zoomed: false,
                        focused: Some(13),
                        root_pane: Some(13),
                    },
                ],
                active_tab: 3,
            }],
            active: Some(0),
            selected: 0,
            sidebar_width: None,
            sidebar_section_split: None,
            collapsed_space_keys: Default::default(),
        };
        let (events, _event_rx) = mpsc::channel(4);

        let (workspaces, terminals, _runtimes) = restore(
            &snapshot,
            None,
            24,
            80,
            0,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            false,
            events,
            Arc::new(Notify::new()),
            Arc::new(RenderSignal::new()),
        );

        let workspace = workspaces.first().expect("workspace should restore");
        assert_eq!(workspace.active_tab, 3);
        assert_eq!(workspace.tabs[3].number, 5);
        let agent_pane = workspace.tabs[3].root_pane;
        let terminal_id = &workspace.tabs[3].panes[&agent_pane].attached_terminal_id;
        assert!(terminals[terminal_id].agent_name.is_none());
        assert_eq!(terminals[terminal_id].managed_agent_kind(), None);
        assert!(workspace
            .pane_details(&terminals)
            .into_iter()
            .all(|detail| detail.pane_id != agent_pane));
    }

    #[test]
    fn legacy_restore_precomputes_missing_public_pane_numbers() {
        let cwd = std::env::current_dir().unwrap();
        let snapshot = WorkspaceSnapshot {
            id: Some("w1".into()),
            custom_name: None,
            identity_cwd: cwd,
            worktree_space: None,
            public_pane_numbers: HashMap::new(),
            next_public_pane_number: 0,
            public_tab_numbers: Vec::new(),
            next_public_tab_number: 0,
            tabs: vec![TabSnapshot {
                custom_name: None,
                layout: LayoutSnapshot::Split {
                    direction: super::super::snapshot::DirectionSnapshot::Horizontal,
                    ratio: 0.5,
                    first: Box::new(LayoutSnapshot::Pane(10)),
                    second: Box::new(LayoutSnapshot::Pane(20)),
                },
                panes: HashMap::new(),
                zoomed: false,
                focused: Some(10),
                root_pane: Some(10),
            }],
            active_tab: 0,
        };
        let mut next_public_pane_number = 1;

        let public_numbers =
            migrated_public_pane_numbers_by_old_raw(&snapshot, &mut next_public_pane_number);

        assert_eq!(public_numbers, HashMap::from([(10, 1), (20, 2)]));
        assert_eq!(next_public_pane_number, 3);
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn native_agent_restore_defers_runtime_launch() {
        let cwd = std::env::current_dir().unwrap();
        let snapshot = SessionSnapshot {
            version: super::super::snapshot::SNAPSHOT_VERSION,
            workspaces: vec![WorkspaceSnapshot {
                id: Some("workspace".into()),
                custom_name: None,
                identity_cwd: cwd.clone(),
                worktree_space: None,
                public_pane_numbers: HashMap::new(),
                next_public_pane_number: 0,
                public_tab_numbers: Vec::new(),
                next_public_tab_number: 0,
                tabs: vec![TabSnapshot {
                    custom_name: None,
                    layout: LayoutSnapshot::Pane(0),
                    panes: HashMap::from([(
                        0,
                        super::super::snapshot::PaneSnapshot {
                            cwd,
                            label: None,
                            agent_name: None,
                            managed_agent_kind: None,
                            agent_session: Some(super::super::snapshot::PaneAgentSessionSnapshot {
                                source: "herdr:codex".into(),
                                agent: "codex".into(),
                                kind: crate::agent_resume::AgentSessionRefKind::Id,
                                value: "codex-session".into(),
                            }),
                            agent_resume: None,
                            launch_argv: None,
                            agent_ended: false,
                            launch_env: Default::default(),
                        },
                    )]),
                    zoomed: false,
                    focused: Some(0),
                    root_pane: Some(0),
                }],
                active_tab: 0,
            }],
            active: Some(0),
            selected: 0,
            sidebar_width: None,
            sidebar_section_split: None,
            collapsed_space_keys: Default::default(),
        };
        let (events, _event_rx) = mpsc::channel(4);

        let (_workspaces, terminals, runtimes) = restore(
            &snapshot,
            None,
            24,
            80,
            0,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            true,
            events,
            Arc::new(Notify::new()),
            Arc::new(RenderSignal::new()),
        );

        let terminal = terminals
            .values()
            .next()
            .expect("native agent restore should create terminal state");
        assert!(
            terminal.pending_agent_resume_plan.is_some(),
            "restored native agent panes should defer resume until client terminal context is known"
        );
        assert!(
            !terminal.respawn_shell_on_exit,
            "deferred agent resume should not use native restore lifecycle before launch"
        );
        assert!(
            runtimes.is_empty(),
            "native agent restore should not spawn a fallback-size runtime during snapshot restore"
        );
        let mut imports = HashMap::new();
        let (_handoff_workspaces, handoff_terminals, handoff_runtimes) = restore_handoff(
            &snapshot,
            0,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            &[],
            &mut imports,
            mpsc::channel(4).0,
            Arc::new(Notify::new()),
            Arc::new(RenderSignal::new()),
        )
        .expect("handoff restore should preserve pending native agent resume");
        let handoff_terminal = handoff_terminals
            .values()
            .next()
            .expect("handoff restore should create terminal state");
        assert!(
            handoff_terminal.pending_agent_resume_plan.is_some(),
            "handoff restore should preserve pending native agent resume intent"
        );
        assert!(
            handoff_runtimes.is_empty(),
            "handoff restore should not replace pending native agent resume with a shell runtime"
        );
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn live_handoff_preserves_hook_status_until_next_report() {
        for state_before_handoff in [AgentState::Working, AgentState::Blocked] {
            let (snapshot, _) = snapshot_with_saved_pane_history();
            let (events, _events_rx) = mpsc::channel(32);
            let (workspaces, mut terminals, runtimes) = restore(
                &snapshot,
                None,
                24,
                80,
                4096,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                false,
                events.clone(),
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            );
            let terminal = terminals.values_mut().next().unwrap();
            terminal
                .set_detected_agent_process_at(crate::detect::Agent::Pi, std::time::Instant::now());
            terminal.set_persisted_agent_session(crate::agent_resume::PersistedAgentSession {
                source: "herdr:pi".into(),
                agent: "pi".into(),
                session_ref: crate::agent_resume::AgentSessionRef::path(
                    "/var/tmp/handoff-test.jsonl",
                )
                .unwrap(),
            });
            terminal.set_hook_authority_with_session_ref(
                "herdr:pi".into(),
                "pi".into(),
                state_before_handoff,
                None,
                Some(
                    crate::agent_resume::AgentSessionRef::path("/var/tmp/handoff-test.jsonl")
                        .unwrap(),
                ),
                Some(1),
            );
            assert_eq!(terminal.state, state_before_handoff);
            let runtimes = crate::terminal::TerminalRuntimeRegistry::from(runtimes);
            let snapshot = crate::persist::capture(&workspaces, &terminals, &runtimes, Some(0), 0);
            let pane_id = workspaces[0].tabs[0].panes.keys().next().copied().unwrap();
            let runtime = runtimes.values().next().unwrap();
            runtime
                .pause_handoff_reader(std::time::Duration::from_secs(2))
                .unwrap();
            let mut state = runtime.handoff_runtime_state(pane_id.raw());
            state.agent_state = terminals.values().next().unwrap().handoff_agent_state();
            let state = serde_json::from_value(serde_json::to_value(state).unwrap()).unwrap();
            let mut imports = HashMap::from([(
                pane_id.raw(),
                crate::handoff_runtime::ImportedHandoffRuntime {
                    master_fd: runtime.duplicate_handoff_fd().unwrap(),
                    state,
                },
            )]);
            let (_, mut restored_terminals, restored_runtimes) = restore_handoff(
                &snapshot,
                4096,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                &[],
                &mut imports,
                events,
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            )
            .unwrap();
            drop(restored_runtimes);
            drop(runtimes);
            let terminal = restored_terminals.values_mut().next().unwrap();
            assert_eq!(terminal.state, state_before_handoff);
            terminal.set_detected_state(Some(crate::detect::Agent::Pi), AgentState::Idle);
            assert_eq!(
                terminal.state, state_before_handoff,
                "screen fallback must not erase the transferred hook status"
            );
            terminal.set_hook_authority_with_session_ref(
                "herdr:pi".into(),
                "pi".into(),
                AgentState::Idle,
                None,
                Some(
                    crate::agent_resume::AgentSessionRef::path("/var/tmp/handoff-test.jsonl")
                        .unwrap(),
                ),
                Some(2),
            );
            assert_eq!(
                terminal.state,
                AgentState::Idle,
                "the next hook report must take effect immediately"
            );
            assert_eq!(
                terminal.finish_agent_process_acquisition(),
                state_before_handoff == AgentState::Blocked
            );
        }
    }

    /// A pane whose shell an earlier server typed `<agent> && exit` into keeps that line across a live handoff, so the new
    /// server treats the pane's end like the old one did. The state of a pane without it is byte for byte what it was before
    /// the field existed, and state from a server that does not know the field reads as false.
    #[tokio::test]
    #[cfg(unix)]
    async fn live_handoff_carries_the_resumed_agent_close_flag_and_adds_nothing_without_it() {
        for flagged in [false, true] {
            let (snapshot, _) = snapshot_with_saved_pane_history();
            let (events, _events_rx) = mpsc::channel(32);
            let (workspaces, terminals, runtimes) = restore(
                &snapshot,
                None,
                24,
                80,
                4096,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                false,
                events.clone(),
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            );
            let snapshot_now = crate::persist::capture(
                &workspaces,
                &terminals,
                &crate::terminal::TerminalRuntimeRegistry::from(HashMap::new()),
                Some(0),
                0,
            );
            let pane_id = workspaces[0].tabs[0].panes.keys().next().copied().unwrap();
            let runtime = runtimes.values().next().unwrap();
            runtime
                .pause_handoff_reader(std::time::Duration::from_secs(2))
                .unwrap();
            let mut state = runtime.handoff_runtime_state(pane_id.raw());
            state.closes_when_resumed_agent_exits = flagged;
            let wire = serde_json::to_value(&state).unwrap();
            assert_eq!(
                wire.get("closes_when_resumed_agent_exits").is_some(),
                flagged,
                "the field is on the wire only when it is true: {wire}"
            );
            let received: crate::handoff_runtime::HandoffRuntimeState =
                serde_json::from_value(wire).unwrap();
            assert_eq!(received.closes_when_resumed_agent_exits, flagged);

            let mut imports = HashMap::from([(
                pane_id.raw(),
                crate::handoff_runtime::ImportedHandoffRuntime {
                    master_fd: runtime.duplicate_handoff_fd().unwrap(),
                    state: received,
                },
            )]);
            let (_, restored_terminals, restored_runtimes) = restore_handoff(
                &snapshot_now,
                4096,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                &[],
                &mut imports,
                events,
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            )
            .expect("handoff restore should import the pane");
            assert_eq!(restored_terminals.len(), 1);
            assert_eq!(
                restored_terminals
                    .values()
                    .next()
                    .unwrap()
                    .closes_when_resumed_agent_exits,
                flagged
            );
            drop(restored_runtimes);
            drop(runtimes);
        }

        // State sent by a server that has never heard of the field.
        let old_state = serde_json::json!({
            "pane_id": 1, "child_pid": 2, "rows": 24, "cols": 80,
            "cell_width_px": 8, "cell_height_px": 16
        });
        let received: crate::handoff_runtime::HandoffRuntimeState =
            serde_json::from_value(old_state).unwrap();
        assert!(!received.closes_when_resumed_agent_exits);
    }

    /// A pane that was started with a command (so its layout holds a launch command), resumed by a restart and typed
    /// `<agent> && exit`, must still end with its agent after a live handoff. Every imported pane with a launch command is
    /// otherwise given a fresh shell when its shell exits, which would keep the pane open as an idle shell, the very thing
    /// the setting removes. A pane that is not flagged keeps that rule as it is (the control).
    #[tokio::test]
    #[cfg(unix)]
    async fn a_handed_off_pane_that_closes_with_its_agent_is_not_given_a_fresh_shell_by_its_launch_command(
    ) {
        let launch_argv = vec!["pi".to_string(), "--model".to_string(), "opus".to_string()];
        for flagged in [false, true] {
            let (snapshot, _) = snapshot_with_saved_pane_history();
            let (events, _events_rx) = mpsc::channel(32);
            let (workspaces, terminals, runtimes) = restore(
                &snapshot,
                None,
                24,
                80,
                4096,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                false,
                events.clone(),
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            );
            let mut snapshot_now = crate::persist::capture(
                &workspaces,
                &terminals,
                &crate::terminal::TerminalRuntimeRegistry::from(HashMap::new()),
                Some(0),
                0,
            );
            // The layout the old server hands over carries the pane's saved launch command.
            for pane in snapshot_now.workspaces[0].tabs[0].panes.values_mut() {
                pane.launch_argv = Some(launch_argv.clone());
            }
            let pane_id = workspaces[0].tabs[0].panes.keys().next().copied().unwrap();
            let runtime = runtimes.values().next().unwrap();
            runtime
                .pause_handoff_reader(std::time::Duration::from_secs(2))
                .unwrap();
            let mut state = runtime.handoff_runtime_state(pane_id.raw());
            state.closes_when_resumed_agent_exits = flagged;
            let mut imports = HashMap::from([(
                pane_id.raw(),
                crate::handoff_runtime::ImportedHandoffRuntime {
                    master_fd: runtime.duplicate_handoff_fd().unwrap(),
                    state,
                },
            )]);
            let (_, restored_terminals, restored_runtimes) = restore_handoff(
                &snapshot_now,
                4096,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                &[],
                &mut imports,
                events,
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            )
            .expect("handoff restore should import the pane");
            assert_eq!(restored_terminals.len(), 1);
            let terminal = restored_terminals.values().next().unwrap();
            assert_eq!(
                terminal.launch_argv.as_deref(),
                Some(launch_argv.as_slice()),
                "the saved launch command must survive the handoff, flagged or not"
            );
            assert_eq!(terminal.closes_when_resumed_agent_exits, flagged);
            assert_eq!(
                terminal.respawn_shell_on_exit, !flagged,
                "flagged={flagged}: a pane typed `<agent> && exit` must close with its agent; any other imported pane with a \
                 launch command keeps getting a fresh shell"
            );
            drop(restored_runtimes);
            drop(runtimes);
        }
    }

    /// The pane's mark crosses a live handoff, so the new server still treats the shell as a leftover. A pane without it adds
    /// nothing to the state, and state from a server that does not know the field reads as no mark.
    #[tokio::test]
    #[cfg(unix)]
    async fn live_handoff_carries_the_ended_mark_and_adds_nothing_without_it() {
        use crate::terminal::state::ShellLeftover;
        for marked in [false, true] {
            let (snapshot, _) = snapshot_with_saved_pane_history();
            let (events, _events_rx) = mpsc::channel(32);
            let (workspaces, terminals, runtimes) = restore(
                &snapshot,
                None,
                24,
                80,
                4096,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                false,
                events.clone(),
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            );
            let snapshot_now = crate::persist::capture(
                &workspaces,
                &terminals,
                &crate::terminal::TerminalRuntimeRegistry::from(HashMap::new()),
                Some(0),
                0,
            );
            let pane_id = workspaces[0].tabs[0].panes.keys().next().copied().unwrap();
            let runtime = runtimes.values().next().unwrap();
            runtime
                .pause_handoff_reader(std::time::Duration::from_secs(2))
                .unwrap();
            let mut state = runtime.handoff_runtime_state(pane_id.raw());
            state.agent_ended = marked;
            let wire = serde_json::to_value(&state).unwrap();
            assert_eq!(
                wire.get("agent_ended").is_some(),
                marked,
                "the field is on the wire only when it is true: {wire}"
            );
            let received: crate::handoff_runtime::HandoffRuntimeState =
                serde_json::from_value(wire).unwrap();
            assert_eq!(received.agent_ended, marked);

            let mut imports = HashMap::from([(
                pane_id.raw(),
                crate::handoff_runtime::ImportedHandoffRuntime {
                    master_fd: runtime.duplicate_handoff_fd().unwrap(),
                    state: received,
                },
            )]);
            let (_, restored_terminals, restored_runtimes) = restore_handoff(
                &snapshot_now,
                4096,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                &[],
                &mut imports,
                events,
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            )
            .expect("handoff restore should import the pane");
            assert_eq!(restored_terminals.len(), 1);
            assert_eq!(
                restored_terminals.values().next().unwrap().shell_leftover,
                if marked {
                    ShellLeftover::AgentEnded
                } else {
                    ShellLeftover::None
                }
            );
            drop(restored_runtimes);
            drop(runtimes);
        }

        let old_state = serde_json::json!({
            "pane_id": 1, "child_pid": 2, "rows": 24, "cols": 80,
            "cell_width_px": 8, "cell_height_px": 16
        });
        let received: crate::handoff_runtime::HandoffRuntimeState =
            serde_json::from_value(old_state).unwrap();
        assert!(!received.agent_ended);
    }

    /// The skip lives in the pass before `restore`, so the setting can be read once at start and a live handoff, which also
    /// goes through restore code, can never lose a pane: `restore` itself brings back every pane, marked or not.
    #[tokio::test]
    async fn restore_itself_brings_back_a_pane_whose_snapshot_carries_the_mark() {
        let (mut snapshot, _) = snapshot_with_saved_pane_history();
        for pane in snapshot.workspaces[0].tabs[0].panes.values_mut() {
            pane.agent_ended = true;
        }
        let (events, _events_rx) = mpsc::channel(8);

        let (workspaces, terminals, runtimes) = restore(
            &snapshot,
            None,
            24,
            80,
            4096,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            false,
            events,
            Arc::new(Notify::new()),
            Arc::new(RenderSignal::new()),
        );

        assert_eq!(workspaces.len(), 1);
        assert_eq!(terminals.len(), 1);
        drop(runtimes);
    }

    /// Two panes hold the same agent session and only the first is marked. The marked pane still holds the session, so the pass
    /// leaves it alone and restore gives the resume to it, the first pane that holds the session, as it does without the
    /// setting: a pane with a session to resume is not a leftover.
    #[tokio::test]
    async fn a_marked_pane_that_still_holds_a_session_is_kept_and_keeps_its_resume() {
        let cwd = std::env::current_dir().unwrap();
        let session_path = test_session_path("shared-session.jsonl");
        let pane = |ended: bool| {
            serde_json::json!({
                "cwd": cwd,
                "agent_session": {"source": "herdr:pi", "agent": "pi", "kind": "path", "value": session_path},
                "agent_ended": ended
            })
        };
        let workspace = |id: &str, raw: u32, ended: bool| {
            serde_json::json!({
                "id": id, "identity_cwd": cwd,
                "tabs": [{"layout": {"Pane": raw}, "panes": {raw.to_string(): pane(ended)},
                          "zoomed": false, "focused": raw, "root_pane": raw}]
            })
        };
        let build = || -> SessionSnapshot {
            serde_json::from_value(serde_json::json!({
                "version": 3, "active": 0, "selected": 0,
                "workspaces": [workspace("w1", 1, true), workspace("w2", 2, false)]
            }))
            .unwrap()
        };
        let restore_with_resume = |snapshot: &SessionSnapshot| {
            let (events, _events_rx) = mpsc::channel(8);
            restore(
                snapshot,
                None,
                24,
                80,
                0,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                true,
                events,
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            )
        };
        let resumed_workspaces = |restored: &RestoredSession| {
            restored
                .0
                .iter()
                .filter(|workspace| {
                    let tab = &workspace.tabs[0];
                    let terminal_id = &tab.panes[&tab.root_pane].attached_terminal_id;
                    restored.1[terminal_id].pending_agent_resume_plan.is_some()
                })
                .map(|workspace| workspace.id.clone())
                .collect::<Vec<_>>()
        };

        // Control: restore alone gives the resume to the first pane that holds the session, the marked one.
        let unpruned = restore_with_resume(&build());
        assert_eq!(resumed_workspaces(&unpruned), vec!["w1".to_string()]);

        let mut snapshot = build();
        super::super::prune_ended_agent_panes(&mut snapshot, &mut None);
        let pruned = restore_with_resume(&snapshot);
        assert_eq!(
            pruned.0.len(),
            2,
            "a marked pane that still holds a session to resume was left out"
        );
        assert_eq!(
            resumed_workspaces(&pruned),
            vec!["w1".to_string()],
            "the marked pane must keep the resume it would have had without the setting"
        );
    }

    #[tokio::test]
    async fn restore_seeds_saved_pane_history_into_runtime() {
        let (snapshot, history) = snapshot_with_saved_pane_history();
        let (events, _events_rx) = mpsc::channel(8);
        let render_notify = Arc::new(Notify::new());
        let render_dirty = Arc::new(RenderSignal::new());

        let (_workspaces, _terminals, runtimes) = restore(
            &snapshot,
            Some(&history),
            5,
            40,
            4096,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            false,
            events,
            render_notify,
            render_dirty,
        );
        let runtime = runtimes
            .values()
            .next()
            .expect("restored runtime should exist");

        let restored_text = runtime.recent_unwrapped_text(10);
        assert!(
            restored_text.contains("RESTORED_HISTORY 👨‍👩‍👧 LINK"),
            "styled Unicode and hyperlink text should survive history replay"
        );

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while runtime.cwd().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = runtime.try_send_bytes(bytes::Bytes::from_static(b"exit\n"));
    }

    #[tokio::test]
    async fn restore_without_history_snapshot_keeps_pane_contents_empty() {
        let (snapshot, _history) = snapshot_with_saved_pane_history();
        let (events, _events_rx) = mpsc::channel(8);
        let render_notify = Arc::new(Notify::new());
        let render_dirty = Arc::new(RenderSignal::new());

        let (_workspaces, _terminals, runtimes) = restore(
            &snapshot,
            None,
            5,
            40,
            4096,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            false,
            events,
            render_notify,
            render_dirty,
        );
        let runtime = runtimes
            .values()
            .next()
            .expect("restored runtime should exist");

        assert!(
            !runtime
                .recent_unwrapped_text(10)
                .contains("RESTORED_HISTORY"),
            "pane history should not restore unless a history snapshot is supplied"
        );

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while runtime.cwd().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = runtime.try_send_bytes(bytes::Bytes::from_static(b"exit\n"));
    }

    #[tokio::test]
    async fn restore_replays_history_by_fingerprint_or_for_an_older_herdr_by_structure() {
        // A history file is replayed when it carries the fingerprint of this layout. One written by an older herdr carries no
        // fingerprint: it is replayed only when its structure fits the saved session. Anything else is ignored.
        // Every mismatch keeps pane 0's own screen in the file, so a restore that skipped the structure check would show it.
        for (case, replayed) in [
            ("a fingerprint of another layout, the same structure", false),
            ("an older herdr, the same structure", true),
            ("an older herdr, one pane more", false),
            ("an older herdr, one tab more", false),
            ("an older herdr, one workspace more", false),
        ] {
            let (mut snapshot, history) = snapshot_with_saved_pane_history();
            let mut value = serde_json::to_value(history).unwrap();
            if case.starts_with("an older herdr") {
                value.as_object_mut().unwrap().remove("layout_fingerprint");
            }
            match case {
                "a fingerprint of another layout, the same structure" => {
                    snapshot.workspaces[0].tabs[0]
                        .panes
                        .get_mut(&0)
                        .unwrap()
                        .cwd = std::env::temp_dir();
                }
                "an older herdr, one pane more" => {
                    let panes = value["workspaces"][0]["tabs"][0]["panes"]
                        .as_object_mut()
                        .unwrap();
                    let screen = panes["0"].clone();
                    panes.insert("9".to_string(), screen);
                }
                "an older herdr, one tab more" => {
                    let tabs = value["workspaces"][0]["tabs"].as_array_mut().unwrap();
                    tabs.push(serde_json::json!({"panes": {}}));
                }
                "an older herdr, one workspace more" => {
                    let workspaces = value["workspaces"].as_array_mut().unwrap();
                    workspaces.push(serde_json::json!({"tabs": []}));
                }
                _ => {}
            }
            let history = serde_json::from_value(value).unwrap();
            let (events, _rx) = mpsc::channel(8);
            let (_, _, runtimes) = restore(
                &snapshot,
                Some(&history),
                5,
                80,
                4096,
                test_restore_shell(),
                crate::config::ShellModeConfig::NonLogin,
                false,
                events,
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            );
            let runtime = runtimes.values().next().unwrap();
            assert_eq!(
                runtime
                    .recent_unwrapped_text(10)
                    .contains("RESTORED_HISTORY"),
                replayed,
                "{case}: screen history must be replayed only when it belongs to the saved layout"
            );
            for (_, runtime) in runtimes {
                runtime.shutdown();
            }
        }
    }

    fn snapshot_with_saved_pane_history() -> (SessionSnapshot, SessionHistorySnapshot) {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        let mut panes = HashMap::new();
        panes.insert(
            0,
            super::super::snapshot::PaneSnapshot {
                cwd: cwd.clone(),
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
        let mut history = SessionHistorySnapshot {
            version: super::super::snapshot::SNAPSHOT_VERSION,
            layout_fingerprint: None,
            workspaces: vec![WorkspaceHistorySnapshot {
                tabs: vec![super::super::snapshot::TabHistorySnapshot {
                    panes: HashMap::from([(
                        0,
                        super::super::snapshot::PaneHistorySnapshot {
                            ansi: concat!(
                                "\x1b[31mRESTORED_HISTORY 👨‍👩‍👧\x1b[0m ",
                                "\x1b]8;;https://example.com\x1b\\LINK\x1b]8;;\x1b\\\r\n"
                            )
                            .to_string(),
                            lines: 1,
                        },
                    )]),
                }],
            }],
        };
        let snapshot = SessionSnapshot {
            version: super::super::snapshot::SNAPSHOT_VERSION,
            workspaces: vec![WorkspaceSnapshot {
                id: Some("workspace".into()),
                custom_name: None,
                identity_cwd: cwd,
                worktree_space: None,
                public_pane_numbers: HashMap::new(),
                next_public_pane_number: 0,
                public_tab_numbers: Vec::new(),
                next_public_tab_number: 0,
                tabs: vec![TabSnapshot {
                    custom_name: None,
                    layout: LayoutSnapshot::Pane(0),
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
            collapsed_space_keys: Default::default(),
        };
        history.layout_fingerprint = super::super::snapshot::layout_fingerprint(&snapshot);
        (snapshot, history)
    }

    #[test]
    fn restore_plan_replays_launch_argv_when_present() {
        // A pi pane launched as `custom-pi --session <old> --model opus` must
        // resume as that program with the flags preserved and exactly one fresh
        // `--session`.
        let old_path = test_session_path("pi-old.jsonl");
        let new_path = test_session_path("pi-new.jsonl");
        let session = super::super::snapshot::PaneAgentSessionSnapshot {
            source: "herdr:pi".into(),
            agent: "pi".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Path,
            value: new_path.clone(),
        };
        let launch_argv = vec![
            "custom-pi".to_string(),
            "--session".to_string(),
            old_path,
            "--model".to_string(),
            "opus".to_string(),
        ];
        assert_eq!(
            restore_plan_for_snapshot(&session, true, Some(&launch_argv))
                .unwrap()
                .argv,
            vec![
                "custom-pi",
                "--model",
                "opus",
                "--session",
                new_path.as_str()
            ]
        );
    }

    #[tokio::test]
    async fn restore_replays_launch_argv_and_carries_it_onto_resumed_terminal() {
        let cwd = std::env::current_dir().unwrap();
        let pi_session_path = test_session_path("pi-resume-session.jsonl");
        let launch_argv = vec![
            "custom-pi".to_string(),
            "--session".to_string(),
            "/old/pi-session.jsonl".to_string(),
            "--model".to_string(),
            "opus".to_string(),
        ];
        let snapshot = SessionSnapshot {
            version: super::super::snapshot::SNAPSHOT_VERSION,
            workspaces: vec![WorkspaceSnapshot {
                id: Some("workspace".into()),
                custom_name: None,
                identity_cwd: cwd.clone(),
                worktree_space: None,
                public_pane_numbers: HashMap::new(),
                next_public_pane_number: 0,
                public_tab_numbers: Vec::new(),
                next_public_tab_number: 0,
                tabs: vec![TabSnapshot {
                    custom_name: None,
                    layout: LayoutSnapshot::Pane(0),
                    panes: HashMap::from([(
                        0,
                        super::super::snapshot::PaneSnapshot {
                            cwd,
                            label: None,
                            agent_name: None,
                            managed_agent_kind: None,
                            agent_session: Some(super::super::snapshot::PaneAgentSessionSnapshot {
                                source: "herdr:pi".into(),
                                agent: "pi".into(),
                                kind: crate::agent_resume::AgentSessionRefKind::Path,
                                value: pi_session_path.clone(),
                            }),
                            agent_resume: None,
                            launch_argv: Some(launch_argv.clone()),
                            agent_ended: false,
                            launch_env: Default::default(),
                        },
                    )]),
                    zoomed: false,
                    focused: Some(0),
                    root_pane: Some(0),
                }],
                active_tab: 0,
            }],
            active: Some(0),
            selected: 0,
            sidebar_width: None,
            sidebar_section_split: None,
            collapsed_space_keys: Default::default(),
        };
        let (events, _event_rx) = mpsc::channel(4);

        // resume_agents_on_restore = true so the pane produces a pending resume.
        let (_workspaces, terminals, _runtimes) = restore(
            &snapshot,
            None,
            24,
            80,
            0,
            test_restore_shell(),
            crate::config::ShellModeConfig::NonLogin,
            true,
            events,
            Arc::new(Notify::new()),
            Arc::new(RenderSignal::new()),
        );

        let terminal = terminals
            .values()
            .next()
            .expect("restored terminal should exist");
        let plan = terminal
            .pending_agent_resume_plan
            .as_ref()
            .expect("resume-enabled pi pane should defer a resume plan");
        // Replays the original `custom-pi` program + `--model opus`, strips the
        // stale `--session /old`, appends exactly one fresh `--session`.
        assert_eq!(
            plan.argv,
            vec![
                "custom-pi",
                "--model",
                "opus",
                "--session",
                pi_session_path.as_str()
            ]
        );
        // The ORIGINAL launch command is carried onto the resumed terminal so it
        // re-persists and survives repeated restarts.
        assert_eq!(
            terminal.launch_argv.as_deref(),
            Some(launch_argv.as_slice())
        );
        // No handoff respawn lifecycle is attached by the native resume path.
        assert!(!terminal.respawn_shell_on_exit);
    }

    /// What `[session] restore_pane_launch_env` does at a restore: the pairs a saved pane holds, limited to the names the setting
    /// lists, reach the restored pane's process. Real shells would do, but a pane's environment is easiest to read from a
    /// stand-in for the shell that writes the variables it was started with into its working directory.
    #[cfg(unix)]
    mod launch_env {
        use super::*;

        fn scratch(name: &str) -> PathBuf {
            let dir = std::env::temp_dir().join(format!(
                "herdr-restore-launch-env-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            // Resolved, so a directory a shell reports equals the one the test names (macOS /var is a link).
            std::fs::canonicalize(dir).unwrap()
        }

        /// A stand-in for the shell that records two variables, in `seen` of its working directory, and then waits.
        fn recording_shell(dir: &std::path::Path) -> String {
            use std::os::unix::fs::PermissionsExt;
            let shell = dir.join("recording-shell");
            std::fs::write(
                &shell,
                "#!/bin/sh\necho \"a=[$RESTORE_TEST_A] b=[$RESTORE_TEST_B]\" > seen.tmp && mv seen.tmp seen\nexec sleep 60\n",
            )
            .unwrap();
            std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
            shell.display().to_string()
        }

        async fn seen(dir: &std::path::Path) -> String {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                if let Ok(text) = std::fs::read_to_string(dir.join("seen")) {
                    return text.trim().to_string();
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "the restored shell never recorded its environment in {}",
                    dir.display()
                );
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }

        type SavedPane<'a> = (
            PathBuf,
            Vec<(&'a str, &'a str)>,
            Option<PaneAgentSessionSnapshot>,
        );

        /// A one-workspace, one-tab session whose panes sit side by side, each with its saved launch env and agent session.
        fn session(panes: Vec<SavedPane<'_>>) -> SessionSnapshot {
            let ids: Vec<u32> = (0..panes.len() as u32).collect();
            let (last, rest) = ids.split_last().expect("a tab has a pane");
            let identity_cwd = panes[0].0.clone();
            SessionSnapshot {
                version: super::super::super::snapshot::SNAPSHOT_VERSION,
                workspaces: vec![WorkspaceSnapshot {
                    id: Some("w".into()),
                    custom_name: None,
                    identity_cwd,
                    worktree_space: None,
                    public_pane_numbers: HashMap::new(),
                    next_public_pane_number: 0,
                    public_tab_numbers: Vec::new(),
                    next_public_tab_number: 0,
                    tabs: vec![TabSnapshot {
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
                        panes: panes
                            .into_iter()
                            .enumerate()
                            .map(|(index, (cwd, env, agent_session))| {
                                (
                                    index as u32,
                                    super::super::super::snapshot::PaneSnapshot {
                                        cwd,
                                        label: None,
                                        agent_name: None,
                                        managed_agent_kind: None,
                                        agent_session,
                                        agent_resume: None,
                                        launch_argv: None,
                                        agent_ended: false,
                                        launch_env: env
                                            .into_iter()
                                            .map(|(name, value)| {
                                                (name.to_string(), value.to_string())
                                            })
                                            .collect(),
                                    },
                                )
                            })
                            .collect(),
                        zoomed: false,
                        focused: Some(0),
                        root_pane: Some(0),
                    }],
                    active_tab: 0,
                }],
                active: Some(0),
                selected: 0,
                sidebar_width: None,
                sidebar_section_split: None,
                collapsed_space_keys: Default::default(),
            }
        }

        fn restore_listing(
            snapshot: &SessionSnapshot,
            shell: &str,
            resume_agents: bool,
            names: &[&str],
        ) -> (RestoredSession, mpsc::Receiver<AppEvent>) {
            let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
            let (events, rx) = mpsc::channel(32);
            let restored = super::super::restore_with_launch_env(
                snapshot,
                None,
                24,
                80,
                0,
                shell,
                crate::config::ShellModeConfig::NonLogin,
                resume_agents,
                &names,
                events,
                Arc::new(Notify::new()),
                Arc::new(RenderSignal::new()),
            );
            (restored, rx)
        }

        fn shut_down(runtimes: HashMap<TerminalId, TerminalRuntime>) {
            for (_, runtime) in runtimes {
                runtime.shutdown();
            }
        }

        fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
            list.iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect()
        }

        /// The listed pairs reach the restored shell, and the pair whose name the setting does not list stays out.
        #[tokio::test]
        async fn a_restored_pane_gets_back_the_saved_pairs_the_setting_lists_and_no_others() {
            let dir = scratch("lists");
            let shell = recording_shell(&dir);
            let snapshot = session(vec![(
                dir.clone(),
                vec![("RESTORE_TEST_A", "/a"), ("RESTORE_TEST_B", "b")],
                None,
            )]);
            let ((_workspaces, _terminals, runtimes), _rx) =
                restore_listing(&snapshot, &shell, false, &["RESTORE_TEST_A"]);
            assert_eq!(seen(&dir).await, "a=[/a] b=[]");
            shut_down(runtimes);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The default is upstream's behaviour: a restore with no names, through either door, gives back nothing, whatever the
        /// saved file holds.
        #[tokio::test]
        async fn a_restore_with_no_names_gives_back_no_launch_env() {
            for through_restore in [true, false] {
                let dir = scratch("default");
                let shell = recording_shell(&dir);
                let snapshot = session(vec![(
                    dir.clone(),
                    vec![("RESTORE_TEST_A", "/a"), ("RESTORE_TEST_B", "b")],
                    None,
                )]);
                let (events, _rx) = mpsc::channel(32);
                let runtimes = if through_restore {
                    let (_workspaces, _terminals, runtimes) = restore(
                        &snapshot,
                        None,
                        24,
                        80,
                        0,
                        &shell,
                        crate::config::ShellModeConfig::NonLogin,
                        false,
                        events,
                        Arc::new(Notify::new()),
                        Arc::new(RenderSignal::new()),
                    );
                    runtimes
                } else {
                    let ((_workspaces, terminals, runtimes), _rx) =
                        restore_listing(&snapshot, &shell, false, &[]);
                    assert!(terminals
                        .values()
                        .all(|terminal| terminal.launch_env.is_empty()));
                    runtimes
                };
                assert_eq!(
                    seen(&dir).await,
                    "a=[] b=[]",
                    "through_restore {through_restore}"
                );
                shut_down(runtimes);
                let _ = std::fs::remove_dir_all(&dir);
            }
        }

        /// A name taken out of the setting between the save and the restore is not applied: the file may hold it, the setting
        /// decides.
        #[tokio::test]
        async fn a_name_taken_out_of_the_setting_after_the_save_is_not_given_back() {
            let dir = scratch("removed");
            let shell = recording_shell(&dir);
            let snapshot = session(vec![(
                dir.clone(),
                vec![("RESTORE_TEST_A", "/a"), ("RESTORE_TEST_B", "b")],
                None,
            )]);
            let ((_workspaces, _terminals, runtimes), _rx) =
                restore_listing(&snapshot, &shell, false, &["RESTORE_TEST_B"]);
            assert_eq!(seen(&dir).await, "a=[] b=[b]");
            shut_down(runtimes);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The restored terminal remembers the pairs it was given, and only those, so the next save writes them again and a
        /// second restart still has them.
        #[tokio::test]
        async fn the_restored_terminal_remembers_the_given_pairs_and_the_next_save_writes_them() {
            let dir = scratch("remembers");
            let shell = recording_shell(&dir);
            let snapshot = session(vec![(
                dir.clone(),
                vec![("RESTORE_TEST_A", "/a"), ("RESTORE_TEST_B", "b")],
                None,
            )]);
            let ((workspaces, terminals, runtimes), _rx) =
                restore_listing(&snapshot, &shell, false, &["RESTORE_TEST_A"]);
            shut_down(runtimes);
            let terminal = terminals.values().next().expect("one restored terminal");
            assert_eq!(terminal.launch_env, pairs(&[("RESTORE_TEST_A", "/a")]));

            let mut saved = crate::persist::capture(
                &workspaces,
                &terminals,
                &crate::terminal::TerminalRuntimeRegistry::new(),
                Some(0),
                0,
            );
            crate::persist::annotate_launch_env(
                &mut saved,
                &workspaces,
                &terminals,
                &["RESTORE_TEST_A".to_string()],
            );
            let pane = saved.workspaces[0].tabs[0].panes.values().next().unwrap();
            assert_eq!(
                pane.launch_env,
                std::collections::BTreeMap::from([(
                    "RESTORE_TEST_A".to_string(),
                    "/a".to_string()
                )])
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A pane that resumes an agent starts its shell later, when a client has told the server the terminal size. That start
        /// is the one a restarted agent pane goes through, so the terminal must hold the pairs for it.
        #[tokio::test]
        async fn a_pane_that_waits_to_resume_an_agent_holds_the_pairs_for_its_later_start() {
            let dir = scratch("deferred");
            let shell = recording_shell(&dir);
            let snapshot = session(vec![(
                dir.clone(),
                vec![("RESTORE_TEST_A", "/a"), ("RESTORE_TEST_B", "b")],
                Some(PaneAgentSessionSnapshot {
                    source: "herdr:pi".into(),
                    agent: "pi".into(),
                    kind: crate::agent_resume::AgentSessionRefKind::Path,
                    value: test_session_path("pi-session.jsonl"),
                }),
            )]);
            let ((_workspaces, terminals, runtimes), _rx) =
                restore_listing(&snapshot, &shell, true, &["RESTORE_TEST_A"]);
            let terminal = terminals.values().next().expect("one restored terminal");
            assert!(
                terminal.pending_agent_resume_plan.is_some(),
                "the pane defers its start"
            );
            assert!(runtimes.is_empty(), "nothing is started yet");
            assert_eq!(terminal.launch_env, pairs(&[("RESTORE_TEST_A", "/a")]));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A pane that cannot start (its directory is gone) is kept as a placeholder, and keeps its pairs, as it keeps its
        /// launch command: the restart that finds the directory again must still have them.
        #[tokio::test]
        async fn a_pane_that_could_not_start_keeps_its_pairs() {
            let dir = scratch("placeholder");
            let shell = recording_shell(&dir);
            let missing = dir.join("no-such-directory");
            assert!(!missing.exists());
            let snapshot = session(vec![(
                missing,
                vec![("RESTORE_TEST_A", "/a"), ("RESTORE_TEST_B", "b")],
                None,
            )]);
            let ((_workspaces, terminals, runtimes), _rx) =
                restore_listing(&snapshot, &shell, false, &["RESTORE_TEST_A"]);
            assert!(runtimes.is_empty());
            let terminal = terminals.values().next().expect("the placeholder terminal");
            assert!(terminal.restore_error.is_some());
            assert_eq!(terminal.launch_env, pairs(&[("RESTORE_TEST_A", "/a")]));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A value with a NUL byte can only come from a hand-edited file, and a process cannot be started with it. The pair is
        /// left out and the pane starts.
        #[tokio::test]
        async fn a_saved_value_with_a_nul_byte_is_left_out_and_the_pane_still_starts() {
            let dir = scratch("nul");
            let shell = recording_shell(&dir);
            let snapshot = session(vec![(
                dir.clone(),
                vec![("RESTORE_TEST_A", "a\0b"), ("RESTORE_TEST_B", "b")],
                None,
            )]);
            let ((_workspaces, terminals, runtimes), _rx) = restore_listing(
                &snapshot,
                &shell,
                false,
                &["RESTORE_TEST_A", "RESTORE_TEST_B"],
            );
            let terminal = terminals.values().next().expect("one restored terminal");
            assert!(
                terminal.restore_error.is_none(),
                "{:?}",
                terminal.restore_error
            );
            assert_eq!(runtimes.len(), 1);
            assert_eq!(terminal.launch_env, pairs(&[("RESTORE_TEST_B", "b")]));
            assert_eq!(seen(&dir).await, "a=[] b=[b]");
            shut_down(runtimes);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A live handoff hands the new server the snapshot the old one captured, which carries the pairs the old server's
        /// setting lists. The new server keeps those its own setting lists on the imported terminal, so its first save writes
        /// them and a restart after the handoff still has them. The process is the old one, so nothing is given to it.
        #[tokio::test]
        async fn a_handed_over_pane_remembers_the_listed_pairs_so_its_next_save_writes_them() {
            for names in [&["RESTORE_TEST_A"][..], &[][..]] {
                let (snapshot, _) = snapshot_with_saved_pane_history();
                let (events, _events_rx) = mpsc::channel(32);
                let (workspaces, terminals, runtimes) = restore(
                    &snapshot,
                    None,
                    24,
                    80,
                    4096,
                    test_restore_shell(),
                    crate::config::ShellModeConfig::NonLogin,
                    false,
                    events.clone(),
                    Arc::new(Notify::new()),
                    Arc::new(RenderSignal::new()),
                );
                let registry = crate::terminal::TerminalRuntimeRegistry::from(runtimes);
                let mut handed_over =
                    crate::persist::capture(&workspaces, &terminals, &registry, Some(0), 0);
                handed_over.workspaces[0].tabs[0]
                    .panes
                    .values_mut()
                    .next()
                    .unwrap()
                    .launch_env = std::collections::BTreeMap::from([
                    ("RESTORE_TEST_A".to_string(), "/a".to_string()),
                    ("RESTORE_TEST_B".to_string(), "b".to_string()),
                ]);
                let pane_id = workspaces[0].tabs[0].panes.keys().next().copied().unwrap();
                let runtime = registry.values().next().unwrap();
                runtime
                    .pause_handoff_reader(std::time::Duration::from_secs(2))
                    .unwrap();
                let mut imports = HashMap::from([(
                    pane_id.raw(),
                    crate::handoff_runtime::ImportedHandoffRuntime {
                        master_fd: runtime.duplicate_handoff_fd().unwrap(),
                        state: runtime.handoff_runtime_state(pane_id.raw()),
                    },
                )]);
                let allowed: Vec<String> = names.iter().map(|name| name.to_string()).collect();
                let (restored_workspaces, restored_terminals, restored_runtimes) = restore_handoff(
                    &handed_over,
                    4096,
                    test_restore_shell(),
                    crate::config::ShellModeConfig::NonLogin,
                    &allowed,
                    &mut imports,
                    events,
                    Arc::new(Notify::new()),
                    Arc::new(RenderSignal::new()),
                )
                .unwrap();
                drop(restored_runtimes);
                drop(registry);

                let terminal = restored_terminals.values().next().unwrap();
                let expected = if names.is_empty() {
                    Vec::new()
                } else {
                    pairs(&[("RESTORE_TEST_A", "/a")])
                };
                assert_eq!(terminal.launch_env, expected, "names {names:?}");

                let mut saved = crate::persist::capture(
                    &restored_workspaces,
                    &restored_terminals,
                    &crate::terminal::TerminalRuntimeRegistry::new(),
                    Some(0),
                    0,
                );
                crate::persist::annotate_launch_env(
                    &mut saved,
                    &restored_workspaces,
                    &restored_terminals,
                    &allowed,
                );
                let written = &saved.workspaces[0].tabs[0]
                    .panes
                    .values()
                    .next()
                    .unwrap()
                    .launch_env;
                let expected_map: std::collections::BTreeMap<String, String> =
                    expected.iter().cloned().collect();
                assert_eq!(written, &expected_map, "names {names:?}");
            }
        }
    }
}

//! A pane created with `--env NAME=value` remembers those pairs on its terminal, whichever way it was created, so a save with
//! `[session] restore_pane_launch_env` can write the ones the setting lists. The terminal remembers all of them: the setting is
//! applied when the session is saved and when it is restored, never when the pane is created.

use super::test_support::{exiting_test_command, shutdown_test_runtimes};
use crate::api::schema::{
    LayoutApplyParams, LayoutNode, LayoutPane, PaneSplitParams, SplitDirection, SuccessResponse,
    TabCreateParams, WorkspaceCreateParams,
};
use crate::app::App;
use crate::config::{Config, ShellModeConfig};
use crate::layout::PaneId;
use crate::workspace::Workspace;

fn app_with_workspace() -> App {
    let (_api_tx, api_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut app = App::new(
        &Config::default(),
        crate::app::AppPolicy::TEST,
        None,
        api_rx,
        crate::api::EventHub::default(),
    );
    app.state.default_shell = exiting_test_command().into();
    app.state.shell_mode = ShellModeConfig::NonLogin;
    app.state.workspaces = vec![Workspace::test_new("env")];
    app.state.active = Some(0);
    app.state.selected = 0;
    app.state.ensure_test_terminals();
    app
}

fn env(list: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
    list.iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// The launch env the terminal behind `pane` remembers.
fn remembered(app: &App, ws_idx: usize, pane: PaneId) -> Vec<(String, String)> {
    let terminal_id = app.state.workspaces[ws_idx]
        .terminal_id(pane)
        .cloned()
        .expect("the pane has a terminal");
    app.state.terminals[&terminal_id].launch_env.clone()
}

fn assert_success(response: &str) {
    serde_json::from_str::<SuccessResponse>(response)
        .unwrap_or_else(|err| panic!("not a success response ({err}): {response}"));
}

const GIVEN: [(&str, &str); 3] = [("ZDOTDIR", "/minimal/zsh"), ("SECRET", "b"), ("ABC", "1")];
/// What a pane created with `GIVEN` remembers: the pairs as `--env` normalises them (sorted by name), and nothing else. The
/// managed `HERDR_*` identity is never among them.
const REMEMBERED: [(&str, &str); 3] = [("ABC", "1"), ("SECRET", "b"), ("ZDOTDIR", "/minimal/zsh")];

#[tokio::test]
async fn a_tab_created_with_env_remembers_the_pairs_on_its_terminal() {
    let mut app = app_with_workspace();
    let response = app.handle_tab_create(
        "req".into(),
        TabCreateParams {
            workspace_id: None,
            cwd: None,
            focus: false,
            label: None,
            env: env(&GIVEN),
        },
    );
    assert_success(&response);
    let root = app.state.workspaces[0].tabs[1].root_pane;
    assert_eq!(remembered(&app, 0, root), pairs(&REMEMBERED));
    shutdown_test_runtimes(&mut app);
}

#[tokio::test]
async fn a_split_pane_created_with_env_remembers_the_pairs_on_its_terminal() {
    let mut app = app_with_workspace();
    let target = app.state.workspaces[0].tabs[0].root_pane;
    let response = app.handle_pane_split(
        "req".into(),
        PaneSplitParams {
            workspace_id: None,
            target_pane_id: None,
            direction: SplitDirection::Right,
            ratio: None,
            cwd: None,
            focus: false,
            right_click: Default::default(),
            env: env(&GIVEN),
        },
    );
    assert_success(&response);
    let tab = &app.state.workspaces[0].tabs[0];
    let new_pane = tab
        .panes
        .keys()
        .copied()
        .find(|pane| *pane != target)
        .expect("the split made a pane");
    assert_eq!(remembered(&app, 0, new_pane), pairs(&REMEMBERED));
    // The pane that was split keeps what it had: nothing.
    assert!(remembered(&app, 0, target).is_empty());
    shutdown_test_runtimes(&mut app);
}

#[tokio::test]
async fn a_workspace_created_with_env_remembers_the_pairs_on_its_terminal() {
    let mut app = app_with_workspace();
    let response = app.handle_workspace_create(
        "req".into(),
        WorkspaceCreateParams {
            source_workspace_id: None,
            cwd: None,
            focus: false,
            label: None,
            env: env(&GIVEN),
        },
    );
    assert_success(&response);
    let root = app.state.workspaces[1].tabs[0].root_pane;
    assert_eq!(remembered(&app, 1, root), pairs(&REMEMBERED));
    shutdown_test_runtimes(&mut app);
}

/// A layout's panes carry their own `env`: a pane in a new tab (the first pane of a layout) and a split pane that runs a
/// command are two more creation paths.
#[tokio::test]
async fn the_panes_of_a_layout_remember_the_pairs_their_layout_gave_them() {
    let mut app = app_with_workspace();
    let response = app.handle_layout_apply(
        "req".into(),
        LayoutApplyParams {
            workspace_id: None,
            tab_id: None,
            tab_label: Some("dev".into()),
            focus: false,
            root: LayoutNode::Split {
                direction: SplitDirection::Right,
                ratio: 0.5,
                first: Box::new(LayoutNode::Pane {
                    pane: LayoutPane {
                        env: env(&[("ZDOTDIR", "/first")]),
                        ..Default::default()
                    },
                }),
                second: Box::new(LayoutNode::Pane {
                    pane: LayoutPane {
                        command: Some(vec![exiting_test_command().into()]),
                        env: env(&[("ZDOTDIR", "/second"), ("SECRET", "b")]),
                        ..Default::default()
                    },
                }),
            },
        },
    );
    assert_success(&response);
    let tab = app.state.workspaces[0].tabs.last().expect("the layout tab");
    let mut remembered_by_pane: Vec<Vec<(String, String)>> = tab
        .layout
        .pane_ids()
        .into_iter()
        .map(|pane| remembered(&app, 0, pane))
        .collect();
    remembered_by_pane.sort();
    assert_eq!(
        remembered_by_pane,
        vec![
            pairs(&[("SECRET", "b"), ("ZDOTDIR", "/second")]),
            pairs(&[("ZDOTDIR", "/first")]),
        ]
    );
    shutdown_test_runtimes(&mut app);
}

/// The upstream row: a pane created without `--env` remembers nothing, and in particular not the `HERDR_*` identity herdr gives
/// every pane itself.
#[tokio::test]
async fn a_pane_created_without_env_remembers_nothing() {
    let mut app = app_with_workspace();
    assert_success(&app.handle_tab_create(
        "tab".into(),
        TabCreateParams {
            workspace_id: None,
            cwd: None,
            focus: false,
            label: None,
            env: Default::default(),
        },
    ));
    assert_success(&app.handle_workspace_create(
        "workspace".into(),
        WorkspaceCreateParams {
            source_workspace_id: None,
            cwd: None,
            focus: false,
            label: None,
            env: Default::default(),
        },
    ));
    for (ws_idx, tab_idx) in [(0, 1), (1, 0)] {
        let root = app.state.workspaces[ws_idx].tabs[tab_idx].root_pane;
        assert!(remembered(&app, ws_idx, root).is_empty());
    }
    shutdown_test_runtimes(&mut app);
}

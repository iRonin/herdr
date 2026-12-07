use std::{collections::BTreeSet, num::NonZeroUsize};

use crossterm::event::KeyModifiers;
use serde::{de, Deserialize, Deserializer, Serialize};

use super::{
    ActionKeybinds, BindingConfig, CommandKeybindConfig, IndexedKeybind, Keybinds, SidebarConfig,
    SoundConfig, TabBarRightEntryConfig, ThemeConfig, DEFAULT_MOBILE_WIDTH_THRESHOLD,
    DEFAULT_MOUSE_SCROLL_LINES, DEFAULT_SCROLLBACK_LIMIT_BYTES,
};

pub const DEFAULT_STOP_WAIT_TIMEOUT_MS: u64 = 15_000;
pub const MAX_STOP_WAIT_TIMEOUT_MS: u64 = 300_000;
pub const MAX_TOAST_DELAY_SECONDS: u64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannelConfig {
    #[default]
    Stable,
    Preview,
}

impl UpdateChannelConfig {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Preview => "preview",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default)]
pub struct UpdateConfig {
    pub channel: UpdateChannelConfig,
    pub version_check: bool,
    pub manifest_check: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            channel: default_update_channel(),
            version_check: true,
            manifest_check: true,
        }
    }
}

fn default_update_channel() -> UpdateChannelConfig {
    default_update_channel_for_build(cfg!(windows), crate::build_info::is_preview())
}

fn default_update_channel_for_build(is_windows: bool, is_preview: bool) -> UpdateChannelConfig {
    if is_windows && is_preview {
        UpdateChannelConfig::Preview
    } else {
        UpdateChannelConfig::Stable
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ToastDelivery {
    #[default]
    Off,
    Herdr,
    Terminal,
    System,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema, Default,
)]
#[serde(rename_all = "kebab-case")]
pub enum ToastHerdrPosition {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ToastClipboardPosition {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    #[default]
    BottomCenter,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AgentPanelSortConfig {
    #[default]
    #[serde(alias = "workspaces")]
    Spaces,
    Priority,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AgentPanelScopeConfig {
    #[default]
    All,
    #[serde(alias = "current_workspace")]
    Current,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentPanelModeConfig {
    Priority,
    #[serde(alias = "spaces")]
    Grouped,
    #[serde(alias = "current", alias = "current_workspace")]
    Space,
}

impl AgentPanelModeConfig {
    pub const ALL: [Self; 3] = [Self::Priority, Self::Grouped, Self::Space];

    pub(crate) fn from_state(sort: AgentPanelSortConfig, scope: AgentPanelScopeConfig) -> Self {
        match scope {
            AgentPanelScopeConfig::Current => Self::Space,
            AgentPanelScopeConfig::All => match sort {
                AgentPanelSortConfig::Priority => Self::Priority,
                AgentPanelSortConfig::Spaces => Self::Grouped,
            },
        }
    }

    pub(crate) fn to_state(self) -> (AgentPanelSortConfig, AgentPanelScopeConfig) {
        match self {
            Self::Priority => (AgentPanelSortConfig::Priority, AgentPanelScopeConfig::All),
            Self::Grouped => (AgentPanelSortConfig::Spaces, AgentPanelScopeConfig::All),
            Self::Space => (
                AgentPanelSortConfig::Priority,
                AgentPanelScopeConfig::Current,
            ),
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "priority" => Some(Self::Priority),
            "grouped" | "spaces" => Some(Self::Grouped),
            "space" | "current" | "current_workspace" => Some(Self::Space),
            _ => None,
        }
    }
}

fn default_agent_panel_modes() -> Vec<AgentPanelModeConfig> {
    AgentPanelModeConfig::ALL.to_vec()
}

fn deserialize_agent_panel_modes<'de, D>(
    deserializer: D,
) -> Result<Vec<AgentPanelModeConfig>, D::Error>
where
    D: Deserializer<'de>,
{
    let values = Vec::<String>::deserialize(deserializer)?;
    let mut modes = Vec::with_capacity(values.len());
    for value in values {
        if let Some(mode) = AgentPanelModeConfig::parse(&value) {
            if !modes.contains(&mode) {
                modes.push(mode);
            }
        }
    }
    if modes.is_empty() {
        Ok(default_agent_panel_modes())
    } else {
        Ok(modes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum StatusIndicatorStyle {
    #[default]
    Dots,
    Symbols,
}

impl StatusIndicatorStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dots => "dots",
            Self::Symbols => "symbols",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HostCursorModeConfig {
    #[default]
    Auto,
    Native,
    Drawn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarCollapsedModeConfig {
    #[default]
    Compact,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RightClickPassthroughModifierConfig(Option<KeyModifiers>);

impl RightClickPassthroughModifierConfig {
    pub fn modifiers(self) -> Option<KeyModifiers> {
        self.0
    }
}

impl<'de> Deserialize<'de> for RightClickPassthroughModifierConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        parse_right_click_passthrough_modifier(&value)
            .map(Self)
            .ok_or_else(|| {
                de::Error::custom(
                    "right_click_passthrough_modifier must be empty, off, none, disabled, ctrl/control, alt/option, cmd/command/super, meta, hyper, or a + separated combination without shift",
                )
            })
    }
}

/// Modifier(s) that arm the `ui.tab_close_button` close marker. Terminal mouse reporting encodes
/// only shift/alt/ctrl, so cmd/super/meta/hyper are rejected: they can never reach Herdr in a
/// mouse event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabCloseButtonModifierConfig(KeyModifiers);

impl TabCloseButtonModifierConfig {
    pub fn modifiers(self) -> KeyModifiers {
        self.0
    }
}

impl Default for TabCloseButtonModifierConfig {
    fn default() -> Self {
        Self(KeyModifiers::ALT)
    }
}

impl<'de> Deserialize<'de> for TabCloseButtonModifierConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        parse_tab_close_button_modifier(&value)
            .map(Self)
            .ok_or_else(|| {
                de::Error::custom(
                    "tab_close_button_modifier must be alt/option, ctrl/control, shift, or a + separated combination of them (mouse reporting cannot encode cmd/super/meta/hyper)",
                )
            })
    }
}

fn parse_tab_close_button_modifier(value: &str) -> Option<KeyModifiers> {
    let mut modifiers = KeyModifiers::empty();
    for token in value.trim().split('+') {
        let modifier = match token.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => KeyModifiers::CONTROL,
            "alt" | "option" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            _ => return None,
        };
        modifiers |= modifier;
    }

    (!modifiers.is_empty()).then_some(modifiers)
}

fn parse_right_click_passthrough_modifier(value: &str) -> Option<Option<KeyModifiers>> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("off")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("disabled")
    {
        return Some(None);
    }

    let mut modifiers = KeyModifiers::empty();
    for token in trimmed.split('+') {
        let token = token.trim().to_ascii_lowercase();
        let modifier = match token.as_str() {
            "ctrl" | "control" => KeyModifiers::CONTROL,
            "alt" | "option" => KeyModifiers::ALT,
            "cmd" | "command" | "super" => KeyModifiers::SUPER,
            "meta" => KeyModifiers::META,
            "hyper" => KeyModifiers::HYPER,
            "shift" => return None,
            _ => return None,
        };
        modifiers |= modifier;
    }

    (!modifiers.is_empty()).then_some(Some(modifiers))
}

#[derive(Debug, Clone)]
pub struct ToastConfig {
    pub delivery: ToastDelivery,
    pub delay_seconds: u64,
    pub herdr: HerdrToastConfig,
    pub clipboard: ClipboardToastConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct HerdrToastConfig {
    pub position: ToastHerdrPosition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct ClipboardToastConfig {
    pub enabled: bool,
    pub position: ToastClipboardPosition,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum NewTerminalCwdConfig {
    #[default]
    Follow,
    Home,
    Current,
    Path(String),
}

impl<'de> Deserialize<'de> for NewTerminalCwdConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        match value.trim() {
            "" | "follow" => Ok(Self::Follow),
            "home" => Ok(Self::Home),
            "current" => Ok(Self::Current),
            _ => Ok(Self::Path(value)),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellModeConfig {
    #[default]
    Auto,
    Login,
    NonLogin,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct TerminalConfig {
    /// Executable used for new interactive panes. Empty means SHELL, then /bin/sh.
    pub default_shell: String,
    /// Startup mode for new interactive pane shells.
    pub shell_mode: ShellModeConfig,
    /// CWD policy for new interactive panes, tabs, and workspaces.
    pub new_cwd: NewTerminalCwdConfig,
    /// Render Kitty graphics in compatible outer terminals. Default: true.
    pub kitty_graphics: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    /// Name of the Pi executable on this machine. Pi agents are started with it,
    /// panes running it are detected as Pi agents, and it is the program used to
    /// resume or relaunch them. Blank values fall back to `pi`.
    #[serde(
        default = "default_pi_program",
        deserialize_with = "deserialize_pi_program"
    )]
    pub pi_program: String,
}

fn default_pi_program() -> String {
    "pi".to_string()
}

fn deserialize_pi_program<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let program = String::deserialize(deserializer)?;
    let program = program.trim();
    Ok(if program.is_empty() {
        default_pi_program()
    } else {
        program.to_string()
    })
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            pi_program: default_pi_program(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct SessionConfig {
    /// Resume supported AI-agent panes into their native conversation sessions
    /// when restoring a Herdr session. Default: true.
    pub resume_agents_on_restore: bool,
    /// Milliseconds between automatic agent restores. Zero disables spacing.
    pub startup_per_agent_delay_ms: u32,
    /// Maximum time to wait for `herdr server stop` to finish. Default: 15000ms.
    /// The server-stop command treats zero as the default and caps larger values at 300000ms.
    #[serde(default = "default_stop_timeout_ms")]
    pub stop_timeout_ms: u64,
    /// Rotated copies to keep beside herdr-server.log and herdr-client.log. Default: 0 (none, as upstream).
    /// Read when each herdr process starts; a bad value is reported by `herdr config check` and keeps the other settings.
    pub log_retained_files: crate::logging::LogRetention,
    /// Close a pane in which a server restart resumed an agent when that agent ends normally (exit status 0), instead of
    /// leaving an idle shell. Default: false (as upstream). A crash, a signal or a shell herdr does not know keeps the pane.
    /// A bad value is reported by `herdr config check` and keeps the other settings.
    pub close_pane_when_resumed_agent_exits: crate::agent_resume::CloseResumedPane,
    /// A restore does not bring back a pane whose agent ended and left its shell idle at the prompt. Default: false (as
    /// upstream: every saved pane comes back). Read once, when the server starts and restores its session; the saves a running
    /// server makes follow the live value. A bad value is reported by `herdr config check` and keeps the other settings.
    pub skip_ended_agent_panes_on_restore: crate::agent_resume::SkipEndedPanes,
    /// The names of the launch-env variables (`--env NAME=value`) a pane keeps across a server restart. Default: an empty list (as
    /// upstream: a restored pane starts with none of its launch env). Only the listed names are written to session.json. A save
    /// and a restore follow the live value. A bad value is reported by `herdr config check` and keeps the other settings.
    pub restore_pane_launch_env: crate::persist::RestorePaneLaunchEnv,
    /// The command a server restart types into a pane's shell to resume an agent starts with one space, so a shell that leaves
    /// space-led lines out of its history (zsh `hist_ignore_space`, bash `HISTCONTROL=ignorespace`, fish) does not record it.
    /// Default: false (as upstream: the command is typed exactly as before). Read when each resume command is typed. A bad value
    /// is reported by `herdr config check` and keeps the other settings.
    pub resume_command_leading_space: crate::agent_resume::ResumeLeadingSpace,
}

fn default_stop_timeout_ms() -> u64 {
    DEFAULT_STOP_WAIT_TIMEOUT_MS
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            resume_agents_on_restore: true,
            startup_per_agent_delay_ms: 100,
            stop_timeout_ms: default_stop_timeout_ms(),
            log_retained_files: crate::logging::LogRetention::default(),
            close_pane_when_resumed_agent_exits: crate::agent_resume::CloseResumedPane::default(),
            skip_ended_agent_panes_on_restore: crate::agent_resume::SkipEndedPanes::default(),
            restore_pane_launch_env: crate::persist::RestorePaneLaunchEnv::default(),
            resume_command_leading_space: crate::agent_resume::ResumeLeadingSpace::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigReloadStatus {
    Applied,
    Partial,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ConfigReloadReport {
    pub status: ConfigReloadStatus,
    pub diagnostics: Vec<String>,
}

/// Validate `[ui]` sidebar bound configuration.
///
/// Returns `Some((min, max))` when `min <= max`, `None` otherwise. The two
/// values are funneled through this helper before they reach any
/// `u16::clamp(min, max)` call site (`u16::clamp` panics when `min > max`).
pub fn validated_sidebar_bounds(min: u16, max: u16) -> Option<(u16, u16)> {
    if min <= max {
        Some((min, max))
    } else {
        None
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub onboarding: Option<bool>,
    pub theme: ThemeConfig,
    pub terminal: TerminalConfig,
    #[serde(default)]
    pub agent: AgentConfig,
    pub session: SessionConfig,
    pub server: ServerConfig,
    pub update: UpdateConfig,
    pub keys: KeysConfig,
    pub ui: UiConfig,
    pub worktrees: WorktreesConfig,
    pub advanced: AdvancedConfig,
    pub experimental: ExperimentalConfig,
    pub remote: RemoteConfig,
}

#[derive(Debug)]
pub struct LoadedConfig {
    pub config: Config,
    pub diagnostics: Vec<String>,
    pub invalid_sections: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct KeysConfig {
    /// Prefix key(s) to enter prefix mode (e.g. "ctrl+b", "f12", "esc", or an
    /// array to accept several).
    pub prefix: BindingConfig,
    /// Open keybinding help. Default: "prefix+?"
    pub help: BindingConfig,
    /// Open settings. Default: "prefix+s"
    pub settings: BindingConfig,
    /// Create a new workspace. Default: "prefix+shift+n"
    pub new_workspace: BindingConfig,
    /// Create a Git worktree from the selected workspace. Default: "prefix+shift+g"
    pub new_worktree: BindingConfig,
    /// Open an existing Git worktree from the selected workspace. Unset by default.
    pub open_worktree: BindingConfig,
    /// Delete the selected managed worktree checkout after confirmation. Unset by default.
    pub remove_worktree: BindingConfig,
    /// Rename the selected workspace. Default: "prefix+shift+w"
    pub rename_workspace: BindingConfig,
    /// Close the selected workspace. Default: "prefix+shift+d"
    pub close_workspace: BindingConfig,
    /// Open the workspace navigation surface. Default: "prefix+w"
    pub workspace_picker: BindingConfig,
    /// Open the session navigator. Default: "prefix+g"
    pub goto: BindingConfig,
    /// Move workspace selection up in navigate mode. Default: "up".
    pub navigate_workspace_up: BindingConfig,
    /// Move workspace selection down in navigate mode. Default: "down".
    pub navigate_workspace_down: BindingConfig,
    /// Focus the pane to the left in navigate mode. Default: "h". Left arrow is always an alias.
    pub navigate_pane_left: BindingConfig,
    /// Focus the pane below in navigate mode. Default: "j".
    pub navigate_pane_down: BindingConfig,
    /// Focus the pane above in navigate mode. Default: "k".
    pub navigate_pane_up: BindingConfig,
    /// Focus the pane to the right in navigate mode. Default: "l". Right arrow is always an alias.
    pub navigate_pane_right: BindingConfig,
    /// Detach the current client from its Herdr server. Default: "prefix+q".
    pub detach: BindingConfig,
    /// Reload config.toml in the running app/server. Default: "prefix+shift+r".
    pub reload_config: BindingConfig,
    /// Focus the currently visible notification target. Default: "prefix+o".
    pub open_notification_target: BindingConfig,
    /// Select the previous workspace. Unset by default.
    pub previous_workspace: BindingConfig,
    /// Select the next workspace. Unset by default.
    pub next_workspace: BindingConfig,
    /// Focus the previous agent shown in the agent panel. Unset by default.
    pub previous_agent: BindingConfig,
    /// Focus the next agent shown in the agent panel. Unset by default.
    pub next_agent: BindingConfig,
    /// Focus an agent by index 1-9. Unset by default.
    pub focus_agent: BindingConfig,
    /// Local-client shortcut that sends a clipboard image to a remote Herdr session. Default: "ctrl+v".
    pub remote_image_paste: String,
    /// Create a new tab in the active workspace. Default: "prefix+c"
    pub new_tab: BindingConfig,
    /// Rename the active tab. Default: "prefix+shift+t".
    pub rename_tab: BindingConfig,
    /// Select the previous tab. Default: "prefix+p".
    pub previous_tab: BindingConfig,
    /// Select the next tab. Default: "prefix+n".
    pub next_tab: BindingConfig,
    /// Move the active tab one position toward the front. Unset by default.
    pub move_tab_previous: BindingConfig,
    /// Move the active tab one position toward the back. Unset by default.
    pub move_tab_next: BindingConfig,
    /// Switch to tab 1-9. Default: "prefix+1..9".
    pub switch_tab: BindingConfig,
    /// Switch to workspace 1-9 from prefix mode. Unset by default.
    pub switch_workspace: BindingConfig,
    /// Close the active tab. Default: "prefix+shift+x".
    pub close_tab: BindingConfig,
    /// Rename the focused pane. Default: "prefix+shift+p".
    pub rename_pane: BindingConfig,
    /// Open the focused pane scrollback in $EDITOR. Default: "prefix+e".
    pub edit_scrollback: BindingConfig,
    pub clear_pane: BindingConfig,
    /// Enter keyboard copy mode for the focused pane. Default: "prefix+[".
    pub copy_mode: BindingConfig,
    /// Focus the pane to the left. Default: "prefix+h".
    pub focus_pane_left: BindingConfig,
    /// Focus the pane below. Default: "prefix+j".
    pub focus_pane_down: BindingConfig,
    /// Focus the pane above. Default: "prefix+k".
    pub focus_pane_up: BindingConfig,
    /// Focus the pane to the right. Default: "prefix+l".
    pub focus_pane_right: BindingConfig,
    /// Swap the focused pane with the pane to the left. Default: "prefix+shift+h".
    pub swap_pane_left: BindingConfig,
    /// Swap the focused pane with the pane below. Default: "prefix+shift+j".
    pub swap_pane_down: BindingConfig,
    /// Swap the focused pane with the pane above. Default: "prefix+shift+k".
    pub swap_pane_up: BindingConfig,
    /// Swap the focused pane with the pane to the right. Default: "prefix+shift+l".
    pub swap_pane_right: BindingConfig,
    /// Cycle to the next pane. Default: "prefix+tab".
    pub cycle_pane_next: BindingConfig,
    /// Cycle to the previous pane. Default: "prefix+shift+tab".
    pub cycle_pane_previous: BindingConfig,
    /// Focus the last focused pane across workspaces and tabs. Unset by default.
    pub last_pane: BindingConfig,
    /// Split pane vertically (side by side). Default: "prefix+v"
    pub split_vertical: BindingConfig,
    /// Split pane horizontally (stacked). Default: "prefix+minus"
    pub split_horizontal: BindingConfig,
    /// Close the focused pane. Default: "prefix+x"
    pub close_pane: BindingConfig,
    /// Toggle zoom for the focused pane. Default: "prefix+z"
    #[serde(alias = "fullscreen")]
    pub zoom: BindingConfig,
    /// Enter resize mode. Default: "prefix+r"
    pub resize_mode: BindingConfig,
    /// Resize the focused pane toward the left. Unset by default.
    pub resize_pane_left: BindingConfig,
    /// Resize the focused pane downward. Unset by default.
    pub resize_pane_down: BindingConfig,
    /// Resize the focused pane upward. Unset by default.
    pub resize_pane_up: BindingConfig,
    /// Resize the focused pane toward the right. Unset by default.
    pub resize_pane_right: BindingConfig,
    /// Toggle sidebar collapse. Default: "prefix+b"
    pub toggle_sidebar: BindingConfig,
    /// Optional indexed shortcuts expanded over number keys 1-9.
    pub indexed: IndexedKeysConfig,
    /// Prefix-mode custom command bindings.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<CommandKeybindConfig>,
    #[serde(skip_serializing)]
    pub(crate) user_fields: BTreeSet<&'static str>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct KeysConfigOverlay {
    #[serde(skip_serializing_if = "Option::is_none")]
    prefix: Option<BindingConfig>,
    /// Additional prefix keys published for cross-version compatibility.
    /// Older clients parse `prefix` as a single string and ignore this field;
    /// new clients merge it into the effective prefix list.
    #[serde(skip_serializing_if = "Option::is_none")]
    extra_prefixes: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    help: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new_workspace: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new_worktree: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    open_worktree: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    remove_worktree: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rename_workspace: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    close_workspace: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace_picker: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    goto: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    navigate_workspace_up: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    navigate_workspace_down: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    navigate_pane_left: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    navigate_pane_down: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    navigate_pane_up: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    navigate_pane_right: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detach: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reload_config: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    open_notification_target: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_workspace: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_workspace: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_agent: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_agent: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    focus_agent: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    remote_image_paste: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new_tab: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rename_tab: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_tab: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_tab: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    move_tab_previous: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    move_tab_next: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    switch_tab: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    switch_workspace: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    close_tab: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rename_pane: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    edit_scrollback: Option<BindingConfig>,
    clear_pane: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    copy_mode: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    focus_pane_left: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    focus_pane_down: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    focus_pane_up: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    focus_pane_right: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    swap_pane_left: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    swap_pane_down: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    swap_pane_up: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    swap_pane_right: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cycle_pane_next: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cycle_pane_previous: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_pane: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    split_vertical: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    split_horizontal: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    close_pane: Option<BindingConfig>,
    #[serde(alias = "fullscreen", skip_serializing_if = "Option::is_none")]
    zoom: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resize_mode: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resize_pane_left: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resize_pane_down: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resize_pane_up: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resize_pane_right: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    toggle_sidebar: Option<BindingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    indexed: Option<IndexedKeysConfig>,
    #[serde(skip_serializing)]
    command: Option<Vec<CommandKeybindConfig>>,
}

impl KeysConfigOverlay {
    pub(crate) fn set_prefixes(&mut self, prefixes: &[super::keybinds::KeyCombo]) {
        let mut labels = prefixes
            .iter()
            .map(|combo| super::keybinds::format_key_combo(*combo));
        self.prefix = Some(BindingConfig::One(labels.next().unwrap_or_default()));
        let extra: Vec<String> = labels.collect();
        self.extra_prefixes = (!extra.is_empty()).then_some(BindingConfig::Many(extra));
    }
}

impl<'de> Deserialize<'de> for KeysConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let input = KeysConfigOverlay::deserialize(deserializer)?;
        let mut keys = KeysConfig::default();

        let prefix_was_supplied = input.prefix.is_some() || input.extra_prefixes.is_some();
        let mut prefix_values = Vec::new();
        if let Some(prefix) = input.prefix {
            prefix_values.extend(prefix.into_values());
        }
        if let Some(extra) = input.extra_prefixes {
            prefix_values.extend(extra.into_values());
        }
        if prefix_was_supplied {
            // An explicitly empty list stays empty so prefix validation rejects
            // it and a reload keeps the current keybindings.
            keys.prefix = match prefix_values.len() {
                0 => BindingConfig::Many(Vec::new()),
                1 => BindingConfig::One(prefix_values.remove(0)),
                _ => BindingConfig::Many(prefix_values),
            };
            keys.user_fields.insert("prefix");
        }

        macro_rules! apply_field {
            ($field:ident) => {
                if let Some(value) = input.$field {
                    keys.$field = value;
                    keys.user_fields.insert(stringify!($field));
                }
            };
        }

        apply_field!(help);
        apply_field!(settings);
        apply_field!(new_workspace);
        apply_field!(new_worktree);
        apply_field!(open_worktree);
        apply_field!(remove_worktree);
        apply_field!(rename_workspace);
        apply_field!(close_workspace);
        apply_field!(workspace_picker);
        apply_field!(goto);
        apply_field!(navigate_workspace_up);
        apply_field!(navigate_workspace_down);
        apply_field!(navigate_pane_left);
        apply_field!(navigate_pane_down);
        apply_field!(navigate_pane_up);
        apply_field!(navigate_pane_right);
        apply_field!(detach);
        apply_field!(reload_config);
        apply_field!(open_notification_target);
        apply_field!(previous_workspace);
        apply_field!(next_workspace);
        apply_field!(previous_agent);
        apply_field!(next_agent);
        apply_field!(focus_agent);
        apply_field!(remote_image_paste);
        apply_field!(new_tab);
        apply_field!(rename_tab);
        apply_field!(previous_tab);
        apply_field!(next_tab);
        apply_field!(move_tab_previous);
        apply_field!(move_tab_next);
        apply_field!(switch_tab);
        apply_field!(switch_workspace);
        apply_field!(close_tab);
        apply_field!(rename_pane);
        apply_field!(edit_scrollback);
        apply_field!(clear_pane);
        apply_field!(copy_mode);
        apply_field!(focus_pane_left);
        apply_field!(focus_pane_down);
        apply_field!(focus_pane_up);
        apply_field!(focus_pane_right);
        apply_field!(swap_pane_left);
        apply_field!(swap_pane_down);
        apply_field!(swap_pane_up);
        apply_field!(swap_pane_right);
        apply_field!(cycle_pane_next);
        apply_field!(cycle_pane_previous);
        apply_field!(last_pane);
        apply_field!(split_vertical);
        apply_field!(split_horizontal);
        apply_field!(close_pane);
        apply_field!(zoom);
        apply_field!(resize_mode);
        apply_field!(resize_pane_left);
        apply_field!(resize_pane_down);
        apply_field!(resize_pane_up);
        apply_field!(resize_pane_right);
        apply_field!(toggle_sidebar);
        apply_field!(indexed);
        apply_field!(command);

        Ok(keys)
    }
}

impl KeysConfig {
    pub(crate) fn key_field_is_user_configured(&self, field: &str) -> bool {
        self.user_fields.contains(field)
    }

    pub(crate) fn local_profile(&self, keybinds: &Keybinds) -> KeysConfigOverlay {
        let mut profile = KeysConfigOverlay::default();

        macro_rules! copy_user_field {
            ($field:ident) => {
                if self.user_fields.contains(stringify!($field)) {
                    profile.$field = Some(self.$field.clone());
                }
            };
        }
        macro_rules! copy_effective_action_field {
            ($field:ident, $target:expr) => {
                if self.user_fields.contains(stringify!($field)) {
                    profile.$field = Some(self.$field.clone());
                } else if binding_config_is_effective(&self.$field, &$target) {
                    profile.$field = Some(self.$field.clone());
                } else if binding_config_has_values(&self.$field) {
                    profile.$field = Some(BindingConfig::empty());
                }
            };
        }
        macro_rules! copy_effective_indexed_field {
            ($field:ident, $target:expr) => {
                if self.user_fields.contains(stringify!($field)) {
                    profile.$field = Some(self.$field.clone());
                } else if let Some(effective) = effective_indexed_config(&self.$field, &$target) {
                    profile.$field = Some(effective);
                } else if binding_config_has_values(&self.$field) {
                    profile.$field = Some(BindingConfig::empty());
                }
            };
        }

        profile.prefix = Some(self.prefix.clone());
        copy_effective_action_field!(help, keybinds.help);
        copy_effective_action_field!(settings, keybinds.settings);
        copy_effective_action_field!(new_workspace, keybinds.new_workspace);
        copy_effective_action_field!(new_worktree, keybinds.new_worktree);
        copy_effective_action_field!(open_worktree, keybinds.open_worktree);
        copy_effective_action_field!(remove_worktree, keybinds.remove_worktree);
        copy_effective_action_field!(rename_workspace, keybinds.rename_workspace);
        copy_effective_action_field!(close_workspace, keybinds.close_workspace);
        copy_effective_action_field!(workspace_picker, keybinds.workspace_picker);
        copy_effective_action_field!(goto, keybinds.goto);
        copy_effective_action_field!(navigate_workspace_up, keybinds.navigate.workspace_up);
        copy_effective_action_field!(navigate_workspace_down, keybinds.navigate.workspace_down);
        copy_effective_action_field!(navigate_pane_left, keybinds.navigate.pane_left);
        copy_effective_action_field!(navigate_pane_down, keybinds.navigate.pane_down);
        copy_effective_action_field!(navigate_pane_up, keybinds.navigate.pane_up);
        copy_effective_action_field!(navigate_pane_right, keybinds.navigate.pane_right);
        copy_effective_action_field!(detach, keybinds.detach);
        copy_effective_action_field!(reload_config, keybinds.reload_config);
        copy_effective_action_field!(open_notification_target, keybinds.open_notification_target);
        copy_effective_action_field!(previous_workspace, keybinds.previous_workspace);
        copy_effective_action_field!(next_workspace, keybinds.next_workspace);
        copy_effective_action_field!(previous_agent, keybinds.previous_agent);
        copy_effective_action_field!(next_agent, keybinds.next_agent);
        copy_effective_indexed_field!(focus_agent, keybinds.focus_agent);
        copy_user_field!(remote_image_paste);
        copy_effective_action_field!(new_tab, keybinds.new_tab);
        copy_effective_action_field!(rename_tab, keybinds.rename_tab);
        copy_effective_action_field!(previous_tab, keybinds.previous_tab);
        copy_effective_action_field!(next_tab, keybinds.next_tab);
        copy_effective_action_field!(move_tab_previous, keybinds.move_tab_previous);
        copy_effective_action_field!(move_tab_next, keybinds.move_tab_next);
        copy_effective_indexed_field!(switch_tab, keybinds.switch_tab);
        copy_effective_indexed_field!(switch_workspace, keybinds.switch_workspace);
        copy_effective_action_field!(close_tab, keybinds.close_tab);
        copy_effective_action_field!(rename_pane, keybinds.rename_pane);
        copy_effective_action_field!(edit_scrollback, keybinds.edit_scrollback);
        copy_effective_action_field!(clear_pane, keybinds.clear_pane);
        copy_effective_action_field!(copy_mode, keybinds.copy_mode);
        copy_effective_action_field!(focus_pane_left, keybinds.focus_pane_left);
        copy_effective_action_field!(focus_pane_down, keybinds.focus_pane_down);
        copy_effective_action_field!(focus_pane_up, keybinds.focus_pane_up);
        copy_effective_action_field!(focus_pane_right, keybinds.focus_pane_right);
        copy_effective_action_field!(swap_pane_left, keybinds.swap_pane_left);
        copy_effective_action_field!(swap_pane_down, keybinds.swap_pane_down);
        copy_effective_action_field!(swap_pane_up, keybinds.swap_pane_up);
        copy_effective_action_field!(swap_pane_right, keybinds.swap_pane_right);
        copy_effective_action_field!(cycle_pane_next, keybinds.cycle_pane_next);
        copy_effective_action_field!(cycle_pane_previous, keybinds.cycle_pane_previous);
        copy_effective_action_field!(last_pane, keybinds.last_pane);
        copy_effective_action_field!(split_vertical, keybinds.split_vertical);
        copy_effective_action_field!(split_horizontal, keybinds.split_horizontal);
        copy_effective_action_field!(close_pane, keybinds.close_pane);
        copy_effective_action_field!(zoom, keybinds.zoom);
        copy_effective_action_field!(resize_mode, keybinds.resize_mode);
        copy_effective_action_field!(resize_pane_left, keybinds.resize_pane_left);
        copy_effective_action_field!(resize_pane_down, keybinds.resize_pane_down);
        copy_effective_action_field!(resize_pane_up, keybinds.resize_pane_up);
        copy_effective_action_field!(resize_pane_right, keybinds.resize_pane_right);
        copy_effective_action_field!(toggle_sidebar, keybinds.toggle_sidebar);
        copy_user_field!(indexed);

        profile
    }
}

fn binding_config_has_values(config: &BindingConfig) -> bool {
    config.has_values()
}

fn binding_config_is_effective(config: &BindingConfig, keybinds: &ActionKeybinds) -> bool {
    !binding_config_has_values(config) || !keybinds.bindings.is_empty()
}

fn effective_indexed_config(
    config: &BindingConfig,
    keybinds: &[IndexedKeybind],
) -> Option<BindingConfig> {
    if !binding_config_has_values(config) {
        return Some(config.clone());
    }

    let expected_labels = config.indexed_labels();
    if expected_labels.is_empty() {
        return None;
    }

    let effective_labels: Vec<String> = expected_labels
        .iter()
        .filter(|expected| {
            keybinds
                .iter()
                .any(|binding| binding.label.as_str() == expected.as_str())
        })
        .cloned()
        .collect();

    if effective_labels.is_empty() {
        None
    } else if effective_labels.len() == expected_labels.len() {
        Some(config.clone())
    } else {
        Some(BindingConfig::Many(effective_labels))
    }
}

#[derive(Debug, Default, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct IndexedKeysConfig {
    /// Modifier combo for tab shortcuts 1-9. Unset by default.
    pub tabs: String,
    /// Modifier combo for workspace shortcuts 1-9. Unset by default.
    pub workspaces: String,
    /// Modifier combo for agent shortcuts 1-9. Unset by default.
    pub agents: String,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct WorktreesConfig {
    /// Root directory under which Herdr creates <repo>/<branch-slug> checkouts.
    pub directory: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TabBarPositionConfig {
    #[default]
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaneBordersConfig {
    #[default]
    Auto,
    Always,
    Off,
}

impl PaneBordersConfig {
    pub fn draws_borders(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn shows_borders(self, multi_pane: bool) -> bool {
        self.draws_borders() && (multi_pane || matches!(self, Self::Always))
    }
}

/// Pane scrollback scrollbar presentation. `Always` reserves a gutter column beside the pane,
/// `Auto` keeps the text full width and briefly overlays the rightmost text column after a scroll
/// while the pane stays scrolled back, `Never` hides it entirely.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarMode {
    #[default]
    Always,
    Auto,
    Never,
}

impl ScrollbarMode {
    /// Whether a column is reserved beside the pane, narrowing its text. Only `Always` does; this
    /// is the predicate upstream's `pane_scrollbars = true` used to be.
    pub fn reserves_gutter(self) -> bool {
        matches!(self, Self::Always)
    }
}

impl<'de> Deserialize<'de> for ScrollbarMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ScrollbarModeVisitor;

        impl<'de> de::Visitor<'de> for ScrollbarModeVisitor {
            type Value = ScrollbarMode;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("\"always\", \"auto\", \"never\", or a legacy boolean")
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                // Upstream's own spelling. true/false must keep meaning exactly what they meant
                // when this key was a bool.
                Ok(if value {
                    ScrollbarMode::Always
                } else {
                    ScrollbarMode::Never
                })
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                match value {
                    "always" => Ok(ScrollbarMode::Always),
                    "auto" => Ok(ScrollbarMode::Auto),
                    "never" => Ok(ScrollbarMode::Never),
                    other => Err(E::invalid_value(de::Unexpected::Str(other), &self)),
                }
            }
        }

        deserializer.deserialize_any(ScrollbarModeVisitor)
    }
}

impl<'de> Deserialize<'de> for PaneBordersConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct PaneBordersVisitor;

        impl<'de> de::Visitor<'de> for PaneBordersVisitor {
            type Value = PaneBordersConfig;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("\"auto\", \"always\", \"off\", or a legacy boolean")
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(if value {
                    PaneBordersConfig::Auto
                } else {
                    PaneBordersConfig::Off
                })
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                match value {
                    "auto" => Ok(PaneBordersConfig::Auto),
                    "always" => Ok(PaneBordersConfig::Always),
                    "off" => Ok(PaneBordersConfig::Off),
                    other => Err(E::invalid_value(de::Unexpected::Str(other), &self)),
                }
            }
        }

        deserializer.deserialize_any(PaneBordersVisitor)
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub sidebar_width: u16,
    /// Minimum sidebar width (columns) when expanded. Default: 18.
    pub sidebar_min_width: u16,
    /// Maximum sidebar width (columns) when expanded. Default: 36.
    pub sidebar_max_width: u16,
    /// Start with the sidebar collapsed. Default: false.
    pub sidebar_start_collapsed: bool,
    /// Collapsed sidebar presentation. Default: compact.
    pub sidebar_collapsed_mode: SidebarCollapsedModeConfig,
    /// Terminal width at or below which Herdr uses the mobile single-column layout. Default: 64.
    pub mobile_width_threshold: u16,
    /// Capture mouse input for Herdr's mouse UI. Default: true.
    pub mouse_capture: bool,
    /// Copy text selected with the mouse. Default: true.
    pub copy_on_select: bool,
    /// Host cursor policy. Default: auto.
    pub host_cursor: HostCursorModeConfig,
    /// Modifier that lets right-click gestures pass through to pane apps. Empty disables it.
    pub right_click_passthrough_modifier: RightClickPassthroughModifierConfig,
    /// Force a full host-terminal redraw when the outer terminal regains focus. Default: true.
    pub redraw_on_focus_gained: bool,
    /// Lines to scroll per mouse wheel notch. Default: 3.
    pub mouse_scroll_lines: Option<NonZeroUsize>,
    /// Ask for confirmation before closing a workspace. Default: true.
    pub confirm_close: bool,
    /// Ask for a tab name before creating a new tab. Default: true.
    pub prompt_new_tab_name: bool,
    /// Show an `x` in the last cell of each tab label; Alt-click it to close the tab. Default: false.
    pub tab_close_button: bool,
    /// Modifier that arms the `ui.tab_close_button` close marker. Default: "alt".
    pub tab_close_button_modifier: TabCloseButtonModifierConfig,
    /// Ask for a workspace name before interactive creation. Default: false.
    pub prompt_new_workspace_name: bool,
    /// Draw borders around split panes. auto draws them only for split panes,
    /// always also frames a lone pane (only while pane_outer_borders is
    /// enabled, since every edge of a lone pane is an outer edge), off
    /// disables them. Legacy booleans map true to auto and false to off.
    /// Default: auto.
    pub pane_borders: PaneBordersConfig,
    /// Draw borders along the outside edge of the pane area. Default: true.
    pub pane_outer_borders: bool,
    /// Pane scrollback scrollbar mode. `always`/`true` reserves a column beside the pane,
    /// `auto` keeps the text full width and briefly overlays the rightmost text column after a
    /// scroll, and `never`/`false` hides it. Default: `always`, which is exactly upstream's
    /// `pane_scrollbars = true`.
    ///
    /// The `show_scrollbar` alias is load-bearing, not tidy-up: it is the spelling this fork
    /// shipped before the key was renamed to match upstream, and live configs still use it.
    #[serde(alias = "show_scrollbar")]
    pub pane_scrollbars: ScrollbarMode,
    /// Keep split panes visually separated instead of sharing divider borders. Default: true.
    pub pane_gaps: bool,
    /// Show agent labels in split pane borders when no manual pane label is set. Default: false.
    pub show_agent_labels_on_pane_borders: bool,
    /// Hide the tab row when the workspace has one tab. Default: false.
    pub hide_tab_bar_when_single_tab: bool,
    /// Desktop tab row placement. Default: top.
    pub tab_bar_position: TabBarPositionConfig,
    /// Wrap tabs onto multiple rows instead of using a single scrollable row. Default: false.
    pub tab_bar_wrap: bool,
    /// Show the highest-attention agent status on each top tab. Default: false.
    pub tab_agent_status: bool,
    /// Show the highest-attention agent pane's context percentage and lifecycle marker
    /// on each top tab. Default: false.
    pub tab_agent_context: bool,
    /// Allow dragging a tab from the tab row onto a sidebar workspace entry to
    /// move the tab (and all its panes) to that workspace. Default: false.
    pub tab_drag_move_workspace: bool,
    /// Resize the panes of tabs and workspaces no client is showing whenever a client's pane
    /// area changes, so a background agent already has the right width when its tab is shown.
    /// `false` resizes a tab only while a client shows it and once more when it is shown again.
    /// Default: true, which is upstream's behaviour.
    pub resize_hidden_panes: bool,
    /// Ordered entries shown at the right edge of the desktop tab row. Empty by default.
    pub tab_bar_right: Vec<TabBarRightEntryConfig>,
    /// Text inserted between visible right-side tab bar entries. Default: one space.
    pub tab_bar_right_separator: String,
    /// Format for the outer terminal window title. Empty leaves the title alone.
    /// Default: "{hostname}: {workspace}".
    pub window_title: String,
    /// Agent sidebar ordering. Saved values are "spaces" or "priority". Default: "spaces".
    pub agent_panel_sort: AgentPanelSortConfig,
    /// Agent sidebar scope. Saved values are "all" or "current"; "current_workspace"
    /// is accepted as an alias for "current". Default: "all".
    pub agent_panel_scope: AgentPanelScopeConfig,
    /// Ordered modes for the clickable agent-panel toggle. Unknown and duplicate
    /// entries are ignored. Default: ["priority", "grouped", "space"].
    #[serde(
        default = "default_agent_panel_modes",
        deserialize_with = "deserialize_agent_panel_modes"
    )]
    pub agent_panel_modes: Vec<AgentPanelModeConfig>,
    /// Agent status indicator style. Saved values are "dots" or "symbols". Default: "dots".
    pub status_indicators: StatusIndicatorStyle,
    /// Expanded sidebar row composition.
    pub sidebar: SidebarConfig,
    /// Accent color for highlights, borders, and navigation UI.
    /// Accepts hex (#89b4fa), named colors (cyan, blue), or RGB (rgb(137,180,250)).
    pub accent: String,
    /// Optional visual toast notifications for background workspace events.
    pub toast: ToastConfig,
    /// Play sounds when agents change state in background workspaces.
    pub sound: SoundConfig,
}

/// Cursor shape (DECSCUSR) used for the forced IME anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImeCursorShape {
    Block,
    #[default]
    SteadyBlock,
    Underline,
    SteadyUnderline,
    Bar,
    SteadyBar,
}

impl ImeCursorShape {
    /// Convert to DECSCUSR parameter (1–6).
    pub fn to_decscusr(self) -> u8 {
        match self {
            Self::Block => 1,
            Self::SteadyBlock => 2,
            Self::Underline => 3,
            Self::SteadyUnderline => 4,
            Self::Bar => 5,
            Self::SteadyBar => 6,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    /// Windows: allow ordinary same-account clients to control an elevated server. Default: false.
    #[cfg(windows)]
    pub allow_unelevated_clients: bool,
    /// Virtual terminal width used when no client is attached. Default: 120.
    pub headless_cols: u16,
    /// Virtual terminal height used when no client is attached. Default: 40.
    pub headless_rows: u16,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct AdvancedConfig {
    /// Maximum scrollback buffer size in bytes retained per pane terminal. Default: 10000000.
    #[serde(alias = "scrollback_lines")]
    pub scrollback_limit_bytes: usize,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct RemoteConfig {
    /// Add keepalive fallbacks and private connection reuse for `herdr --remote`.
    /// Set false to run plain ssh unchanged. Default: true.
    pub manage_ssh_config: bool,
    /// Extra ssh config files that remote connections read before the user's own
    /// ssh config, so a machine whose `Host` block lives outside `~/.ssh` can be
    /// reached. `~/` expands to the home directory; missing files are skipped.
    /// Ignored when `manage_ssh_config` is false. Default: [].
    pub ssh_config_files: Vec<String>,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            manage_ssh_config: true,
            ssh_config_files: Vec::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ExperimentalConfig {
    /// Allow launching herdr inside an existing herdr pane. Default: false.
    pub allow_nested: bool,
    /// Deprecated compatibility key for `terminal.kitty_graphics`.
    pub kitty_graphics: Option<bool>,
    /// Persist pane screen history to session-history.json. Default: false.
    pub pane_history: bool,
    /// Expose the focused pane's cursor anchor to the outer terminal even when
    /// the pane requested `?25l`, so macOS native input methods keep tracking
    /// the candidate window when TUIs paint their own cursor (Claude Code, pi,
    /// codex, etc.). Default: false.
    ///
    /// When the pane reports no cursor position, falls back to the pane's
    /// top-left so a stable IME anchor is always available.
    ///
    /// Trade-off when enabled: an extra hardware cursor will be visible in the
    /// outer terminal for apps that hide the cursor without painting a
    /// replacement (vim normal mode, etc.). See #149.
    pub reveal_hidden_cursor_for_cjk_ime: bool,
    /// Restrict `reveal_hidden_cursor_for_cjk_ime` to focused panes whose
    /// detected agent matches one of these names (case-insensitive). Empty
    /// list means apply to any focused pane. Unknown agent names are ignored;
    /// if the list contains no valid names, the reveal does not apply.
    /// Accepted names: pi, claude, codex, gemini, cursor, devin, cline,
    /// opencode, copilot, kimi, kiro, droid, amp, grok, hermes, kilo,
    /// qodercli, qoder, qwen, qwen-code, letta, letta-code, maki.
    /// Default: empty.
    pub cjk_ime_agents: Vec<String>,
    /// Cursor shape rendered for the IME anchor when
    /// `reveal_hidden_cursor_for_cjk_ime` is enabled. Default: "steady_block".
    pub cjk_ime_cursor_shape: ImeCursorShape,
    /// While prefix mode is active, temporarily switch the host input source
    /// to an ASCII-capable mode so prefix commands are read as ASCII even when
    /// an IME is active, then restore the previous input source when prefix
    /// mode exits. On macOS this selects the ASCII-capable keyboard layout; on
    /// Windows it switches the IME to English (ASCII) input. Windows support is
    /// currently limited to the Korean IME; with an IME for any other language,
    /// the input source is left unchanged. macOS and Windows only; a no-op
    /// elsewhere and a best-effort no-op if the switch fails.
    /// Default: false.
    pub switch_ascii_input_source_in_prefix: bool,
}

impl Default for KeysConfig {
    fn default() -> Self {
        Self {
            prefix: BindingConfig::one("ctrl+b"),
            help: BindingConfig::one("prefix+?"),
            settings: BindingConfig::one("prefix+s"),
            new_workspace: BindingConfig::one("prefix+shift+n"),
            new_worktree: BindingConfig::one("prefix+shift+g"),
            open_worktree: BindingConfig::empty(),
            remove_worktree: BindingConfig::empty(),
            rename_workspace: BindingConfig::one("prefix+shift+w"),
            close_workspace: BindingConfig::one("prefix+shift+d"),
            workspace_picker: BindingConfig::one("prefix+w"),
            goto: BindingConfig::one("prefix+g"),
            navigate_workspace_up: BindingConfig::one("up"),
            navigate_workspace_down: BindingConfig::one("down"),
            navigate_pane_left: BindingConfig::one("h"),
            navigate_pane_down: BindingConfig::one("j"),
            navigate_pane_up: BindingConfig::one("k"),
            navigate_pane_right: BindingConfig::one("l"),
            detach: BindingConfig::one("prefix+q"),
            reload_config: BindingConfig::one("prefix+shift+r"),
            open_notification_target: BindingConfig::one("prefix+o"),
            previous_workspace: BindingConfig::empty(),
            next_workspace: BindingConfig::empty(),
            previous_agent: BindingConfig::empty(),
            next_agent: BindingConfig::empty(),
            focus_agent: BindingConfig::empty(),
            remote_image_paste: "ctrl+v".into(),
            new_tab: BindingConfig::one("prefix+c"),
            rename_tab: BindingConfig::one("prefix+shift+t"),
            previous_tab: BindingConfig::one("prefix+p"),
            next_tab: BindingConfig::one("prefix+n"),
            move_tab_previous: BindingConfig::empty(),
            move_tab_next: BindingConfig::empty(),
            switch_tab: BindingConfig::one("prefix+1..9"),
            switch_workspace: BindingConfig::empty(),
            close_tab: BindingConfig::one("prefix+shift+x"),
            rename_pane: BindingConfig::one("prefix+shift+p"),
            edit_scrollback: BindingConfig::one("prefix+e"),
            clear_pane: BindingConfig::default(),
            copy_mode: BindingConfig::one("prefix+["),
            focus_pane_left: BindingConfig::one("prefix+h"),
            focus_pane_down: BindingConfig::one("prefix+j"),
            focus_pane_up: BindingConfig::one("prefix+k"),
            focus_pane_right: BindingConfig::one("prefix+l"),
            swap_pane_left: BindingConfig::one("prefix+shift+h"),
            swap_pane_down: BindingConfig::one("prefix+shift+j"),
            swap_pane_up: BindingConfig::one("prefix+shift+k"),
            swap_pane_right: BindingConfig::one("prefix+shift+l"),
            cycle_pane_next: BindingConfig::one("prefix+tab"),
            cycle_pane_previous: BindingConfig::one("prefix+shift+tab"),
            last_pane: BindingConfig::empty(),
            split_vertical: BindingConfig::one("prefix+v"),
            split_horizontal: BindingConfig::one("prefix+minus"),
            close_pane: BindingConfig::one("prefix+x"),
            zoom: BindingConfig::one("prefix+z"),
            resize_mode: BindingConfig::one("prefix+r"),
            resize_pane_left: BindingConfig::empty(),
            resize_pane_down: BindingConfig::empty(),
            resize_pane_up: BindingConfig::empty(),
            resize_pane_right: BindingConfig::empty(),
            toggle_sidebar: BindingConfig::one("prefix+b"),
            indexed: IndexedKeysConfig::default(),
            command: Vec::new(),
            user_fields: BTreeSet::new(),
        }
    }
}

impl Default for WorktreesConfig {
    fn default() -> Self {
        Self {
            directory: "~/.herdr/worktrees".into(),
        }
    }
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            sidebar_width: 26,
            sidebar_min_width: 18,
            sidebar_max_width: 36,
            sidebar_start_collapsed: false,
            sidebar_collapsed_mode: SidebarCollapsedModeConfig::Compact,
            mobile_width_threshold: DEFAULT_MOBILE_WIDTH_THRESHOLD,
            mouse_capture: true,
            copy_on_select: true,
            host_cursor: HostCursorModeConfig::Auto,
            right_click_passthrough_modifier: RightClickPassthroughModifierConfig::default(),
            redraw_on_focus_gained: true,
            mouse_scroll_lines: None,
            confirm_close: true,
            prompt_new_tab_name: true,
            tab_close_button: false,
            tab_close_button_modifier: TabCloseButtonModifierConfig::default(),
            prompt_new_workspace_name: false,
            pane_borders: PaneBordersConfig::Auto,
            pane_outer_borders: true,
            pane_scrollbars: ScrollbarMode::Always,
            pane_gaps: true,
            show_agent_labels_on_pane_borders: false,
            hide_tab_bar_when_single_tab: false,
            tab_bar_position: TabBarPositionConfig::Top,
            tab_bar_wrap: false,
            tab_agent_status: false,
            tab_agent_context: false,
            tab_drag_move_workspace: false,
            resize_hidden_panes: true,
            tab_bar_right: Vec::new(),
            tab_bar_right_separator: " ".into(),
            window_title: super::window_title::default_window_title(),
            agent_panel_sort: AgentPanelSortConfig::Spaces,
            agent_panel_scope: AgentPanelScopeConfig::All,
            agent_panel_modes: default_agent_panel_modes(),
            status_indicators: StatusIndicatorStyle::Dots,
            sidebar: SidebarConfig::default(),
            accent: "cyan".into(),
            toast: ToastConfig::default(),
            sound: SoundConfig::default(),
        }
    }
}

impl UiConfig {
    pub fn mouse_scroll_lines(&self) -> usize {
        self.mouse_scroll_lines
            .map(NonZeroUsize::get)
            .unwrap_or(DEFAULT_MOUSE_SCROLL_LINES)
    }

    pub fn right_click_passthrough_modifiers(&self) -> Option<KeyModifiers> {
        self.right_click_passthrough_modifier.modifiers()
    }
}

impl Default for ToastConfig {
    fn default() -> Self {
        Self {
            delivery: ToastDelivery::Off,
            delay_seconds: 1,
            herdr: HerdrToastConfig::default(),
            clipboard: ClipboardToastConfig::default(),
        }
    }
}

impl Default for HerdrToastConfig {
    fn default() -> Self {
        Self {
            position: ToastHerdrPosition::BottomRight,
        }
    }
}

impl Default for ClipboardToastConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            position: ToastClipboardPosition::BottomCenter,
        }
    }
}

impl<'de> Deserialize<'de> for ToastConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct RawToastConfig {
            delivery: Option<ToastDelivery>,
            enabled: Option<bool>,
            delay_seconds: Option<u64>,
            herdr: HerdrToastConfig,
            clipboard: ClipboardToastConfig,
        }

        let raw = RawToastConfig::deserialize(deserializer)?;
        let legacy_delivery = match raw.enabled {
            Some(true) => ToastDelivery::Herdr,
            Some(false) | None => ToastDelivery::Off,
        };
        let delivery = raw.delivery.unwrap_or(legacy_delivery);
        let default = Self::default();
        let delay_seconds = raw.delay_seconds.unwrap_or(default.delay_seconds);
        if delay_seconds > MAX_TOAST_DELAY_SECONDS {
            return Err(de::Error::custom(format!(
                "ui.toast.delay_seconds must be between 0 and {MAX_TOAST_DELAY_SECONDS}"
            )));
        }
        Ok(Self {
            delivery,
            delay_seconds,
            herdr: raw.herdr,
            clipboard: raw.clipboard,
        })
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            allow_unelevated_clients: false,
            headless_cols: crate::config::DEFAULT_HEADLESS_COLS,
            headless_rows: crate::config::DEFAULT_HEADLESS_ROWS,
        }
    }
}

impl Default for AdvancedConfig {
    fn default() -> Self {
        Self {
            scrollback_limit_bytes: DEFAULT_SCROLLBACK_LIMIT_BYTES,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_config_defaults_and_parses() {
        let default_config = Config::default();
        assert_eq!(default_config.update.channel, default_update_channel());
        assert!(default_config.update.version_check);
        assert!(default_config.update.manifest_check);

        let toml = r#"
[update]
channel = "preview"
version_check = false
manifest_check = false
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.update.channel, UpdateChannelConfig::Preview);
        assert_eq!(config.update.channel.as_str(), "preview");
        assert!(!config.update.version_check);
        assert!(!config.update.manifest_check);
    }

    #[test]
    fn update_channel_default_follows_windows_build_identity() {
        assert_eq!(
            default_update_channel_for_build(true, true),
            UpdateChannelConfig::Preview
        );
        assert_eq!(
            default_update_channel_for_build(true, false),
            UpdateChannelConfig::Stable
        );
        assert_eq!(
            default_update_channel_for_build(false, true),
            UpdateChannelConfig::Stable
        );
    }

    #[test]
    fn missing_update_channel_uses_build_default() {
        let empty: Config = toml::from_str("").unwrap();
        let without_update_channel: Config =
            toml::from_str("[update]\nversion_check = false").unwrap();

        assert_eq!(Config::default().update.channel, default_update_channel());
        assert_eq!(empty.update.channel, default_update_channel());
        assert_eq!(
            without_update_channel.update.channel,
            default_update_channel()
        );
    }

    #[test]
    fn pi_program_defaults_to_pi_and_parses_override() {
        let default_config: Config = toml::from_str("").unwrap();
        assert_eq!(default_config.agent.pi_program, "pi");

        let config: Config = toml::from_str(
            r#"
[agent]
pi_program = "custom-pi"
"#,
        )
        .unwrap();
        assert_eq!(config.agent.pi_program, "custom-pi");
    }

    #[test]
    fn pi_program_normalizes_whitespace_and_defaults_blank_values_to_pi() {
        for value in ["", "   ", "\t\n"] {
            let config: Config =
                toml::from_str(&format!("[agent]\npi_program = {:?}\n", value)).unwrap();
            assert_eq!(config.agent.pi_program, "pi");
        }

        let config: Config = toml::from_str(
            r#"
[agent]
pi_program = "  custom-pi  "
"#,
        )
        .unwrap();
        assert_eq!(config.agent.pi_program, "custom-pi");
    }

    #[test]
    fn terminal_default_shell_defaults_empty_and_parses() {
        let default_config = Config::default();
        assert!(default_config.terminal.default_shell.is_empty());
        assert_eq!(default_config.terminal.shell_mode, ShellModeConfig::Auto);

        let toml = r#"
[terminal]
default_shell = "nu"
shell_mode = "non_login"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.terminal.default_shell, "nu");
        assert_eq!(config.terminal.shell_mode, ShellModeConfig::NonLogin);
    }

    #[test]
    fn terminal_new_cwd_defaults_follow_and_parses() {
        let default_config = Config::default();
        assert_eq!(
            default_config.terminal.new_cwd,
            NewTerminalCwdConfig::Follow
        );

        let config: Config = toml::from_str(
            r#"
[terminal]
new_cwd = "home"
"#,
        )
        .unwrap();
        assert_eq!(config.terminal.new_cwd, NewTerminalCwdConfig::Home);

        let config: Config = toml::from_str(
            r#"
[terminal]
new_cwd = "~/Projects"
"#,
        )
        .unwrap();
        assert_eq!(
            config.terminal.new_cwd,
            NewTerminalCwdConfig::Path("~/Projects".into())
        );
    }

    #[test]
    fn resume_agents_on_restore_defaults_on_and_parses() {
        let default_config = Config::default();
        assert!(default_config.session.resume_agents_on_restore);
        assert_eq!(default_config.session.startup_per_agent_delay_ms, 100);

        let toml = r#"
[session]
resume_agents_on_restore = false
startup_per_agent_delay_ms = 0
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(!config.session.resume_agents_on_restore);
        assert_eq!(config.session.startup_per_agent_delay_ms, 0);
    }

    #[test]
    fn stop_timeout_defaults_to_fifteen_seconds_and_parses() {
        assert_eq!(DEFAULT_STOP_WAIT_TIMEOUT_MS, 15_000);

        let default_config: Config = toml::from_str("").unwrap();
        assert_eq!(
            default_config.session.stop_timeout_ms,
            DEFAULT_STOP_WAIT_TIMEOUT_MS
        );

        let config: Config = toml::from_str(
            r#"
[session]
stop_timeout_ms = 5000
"#,
        )
        .unwrap();
        assert_eq!(config.session.stop_timeout_ms, 5_000);
    }

    #[test]
    fn log_retained_files_defaults_to_none_as_upstream_and_parses() {
        let default_config: Config = toml::from_str("").unwrap();
        assert_eq!(default_config.session.log_retained_files.files(), 0);
        assert_eq!(default_config.session.log_retained_files.problem(), None);
        assert_eq!(Config::default().session.log_retained_files.files(), 0);

        let config: Config = toml::from_str("[session]\nlog_retained_files = 3\n").unwrap();
        assert_eq!(config.session.log_retained_files.files(), 3);
        assert!(config.collect_diagnostics().is_empty());
    }

    #[test]
    fn a_bad_log_retained_files_value_parses_and_is_reported_as_a_diagnostic() {
        for (value, kept) in [
            ("\"many\"", 0),
            ("true", 0),
            ("2.5", 0),
            ("-1", 0),
            ("11", 10),
            ("[1, 2]", 0),
            // A datetime and an inline table reach the type as a map, not as a scalar.
            ("1979-05-27", 0),
            ("{ files = 3 }", 0),
        ] {
            let toml = format!("[session]\nlog_retained_files = {value}\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n");
            let config: Config = toml::from_str(&toml)
                .unwrap_or_else(|err| panic!("{value} must not fail the whole config: {err}"));
            assert_eq!(config.session.log_retained_files.files(), kept, "{value}");
            assert_eq!(config.session.stop_timeout_ms, 5000, "{value}");
            assert_eq!(config.agent.pi_program, "custom-pi", "{value}");
            let diagnostics = config.collect_diagnostics();
            assert_eq!(diagnostics.len(), 1, "{value}: {diagnostics:?}");
            assert!(
                diagnostics[0].contains("session.log_retained_files"),
                "{diagnostics:?}"
            );
            // `config_diagnostic_summary` words its notice from these phrases: a bad value for this one key must not
            // claim that the defaults are in use.
            assert!(
                !diagnostics[0].contains("using defaults"),
                "{diagnostics:?}"
            );
            assert!(
                !diagnostics[0].contains("keeping current config"),
                "{diagnostics:?}"
            );
        }
    }

    #[test]
    fn close_pane_when_resumed_agent_exits_defaults_off_as_upstream_and_parses() {
        let default_config: Config = toml::from_str("").unwrap();
        assert!(!default_config
            .session
            .close_pane_when_resumed_agent_exits
            .enabled());
        assert_eq!(
            default_config
                .session
                .close_pane_when_resumed_agent_exits
                .problem(),
            None
        );
        assert!(!Config::default()
            .session
            .close_pane_when_resumed_agent_exits
            .enabled());

        for (value, enabled) in [("true", true), ("false", false)] {
            let config: Config = toml::from_str(&format!(
                "[session]\nclose_pane_when_resumed_agent_exits = {value}\n"
            ))
            .unwrap();
            assert_eq!(
                config.session.close_pane_when_resumed_agent_exits.enabled(),
                enabled,
                "{value}"
            );
            assert!(config.collect_diagnostics().is_empty(), "{value}");
        }
    }

    /// A wrong type for the key is that key's problem alone. If it were a parse error, herdr would fall back to the defaults
    /// for every setting in the file, and one of them can be the program name it detects the Pi agent by.
    #[test]
    fn a_bad_close_pane_when_resumed_agent_exits_value_parses_off_and_is_reported_as_a_diagnostic()
    {
        for (value, type_name) in [
            ("\"yes\"", "string"),
            ("1", "integer"),
            ("0", "integer"),
            ("2.5", "float"),
            ("[true]", "array"),
            // A datetime and an inline table reach the type as a map, not as a scalar.
            ("1979-05-27", "datetime"),
            ("{ enabled = true }", "table"),
        ] {
            let toml = format!("[session]\nclose_pane_when_resumed_agent_exits = {value}\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n");
            let config: Config = toml::from_str(&toml)
                .unwrap_or_else(|err| panic!("{value} must not fail the whole config: {err}"));
            assert!(
                !config.session.close_pane_when_resumed_agent_exits.enabled(),
                "{value}"
            );
            assert_eq!(config.session.stop_timeout_ms, 5000, "{value}");
            assert_eq!(config.agent.pi_program, "custom-pi", "{value}");
            let diagnostics = config.collect_diagnostics();
            assert_eq!(diagnostics.len(), 1, "{value}: {diagnostics:?}");
            assert_eq!(
                diagnostics[0],
                format!("session.close_pane_when_resumed_agent_exits must be true or false (got {type_name}); keeping it off"),
                "{value}"
            );
            // `config_diagnostic_summary` words its notice from these phrases: a bad value for this one key must not
            // claim that the defaults are in use.
            assert!(
                !diagnostics[0].contains("using defaults"),
                "{diagnostics:?}"
            );
            assert!(
                !diagnostics[0].contains("keeping current config"),
                "{diagnostics:?}"
            );
        }
    }

    #[test]
    fn skip_ended_agent_panes_on_restore_defaults_off_as_upstream_and_parses() {
        let default_config: Config = toml::from_str("").unwrap();
        assert!(!default_config
            .session
            .skip_ended_agent_panes_on_restore
            .enabled());
        assert_eq!(
            default_config
                .session
                .skip_ended_agent_panes_on_restore
                .problem(),
            None
        );
        assert!(!Config::default()
            .session
            .skip_ended_agent_panes_on_restore
            .enabled());

        for (value, enabled) in [("true", true), ("false", false)] {
            let config: Config = toml::from_str(&format!(
                "[session]\nskip_ended_agent_panes_on_restore = {value}\n"
            ))
            .unwrap();
            assert_eq!(
                config.session.skip_ended_agent_panes_on_restore.enabled(),
                enabled,
                "{value}"
            );
            assert!(config.collect_diagnostics().is_empty(), "{value}");
        }
    }

    /// A wrong type for the key is that key's problem alone. If it were a parse error, herdr would fall back to the defaults
    /// for every setting in the file, and one of them can be the program name it detects the Pi agent by.
    #[test]
    fn a_bad_skip_ended_agent_panes_on_restore_value_parses_off_and_is_reported_as_a_diagnostic() {
        for (value, type_name) in [
            ("\"yes\"", "string"),
            ("1", "integer"),
            ("0", "integer"),
            ("2.5", "float"),
            ("[true]", "array"),
            // A datetime and an inline table reach the type as a map, not as a scalar.
            ("1979-05-27", "datetime"),
            ("{ enabled = true }", "table"),
        ] {
            let toml = format!("[session]\nskip_ended_agent_panes_on_restore = {value}\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n");
            let config: Config = toml::from_str(&toml)
                .unwrap_or_else(|err| panic!("{value} must not fail the whole config: {err}"));
            assert!(
                !config.session.skip_ended_agent_panes_on_restore.enabled(),
                "{value}"
            );
            assert_eq!(config.session.stop_timeout_ms, 5000, "{value}");
            assert_eq!(config.agent.pi_program, "custom-pi", "{value}");
            let diagnostics = config.collect_diagnostics();
            assert_eq!(diagnostics.len(), 1, "{value}: {diagnostics:?}");
            assert_eq!(
                diagnostics[0],
                format!("session.skip_ended_agent_panes_on_restore must be true or false (got {type_name}); keeping it off"),
                "{value}"
            );
            // `config_diagnostic_summary` words its notice from these phrases: a bad value for this one key must not
            // claim that the defaults are in use.
            assert!(
                !diagnostics[0].contains("using defaults"),
                "{diagnostics:?}"
            );
            assert!(
                !diagnostics[0].contains("keeping current config"),
                "{diagnostics:?}"
            );
        }
    }

    /// The default is upstream's behaviour (off). A wrong type is that key's problem alone: if it were a parse error, herdr would
    /// fall back to the defaults for every setting in the file, and one of them can be the program name it detects the Pi agent by.
    #[test]
    fn resume_command_leading_space_defaults_off_parses_and_a_bad_value_resets_nothing_else() {
        let default_config: Config = toml::from_str("").unwrap();
        assert!(!default_config
            .session
            .resume_command_leading_space
            .enabled());
        assert!(default_config.collect_diagnostics().is_empty());

        for (value, enabled) in [("true", true), ("false", false)] {
            let config: Config = toml::from_str(&format!(
                "[session]\nresume_command_leading_space = {value}\n"
            ))
            .unwrap();
            assert_eq!(
                config.session.resume_command_leading_space.enabled(),
                enabled,
                "{value}"
            );
            assert!(config.collect_diagnostics().is_empty(), "{value}");
        }

        let config: Config = toml::from_str(
            "[session]\nresume_command_leading_space = \"yes\"\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n",
        )
        .expect("a bad value must not fail the whole config");
        assert!(!config.session.resume_command_leading_space.enabled());
        assert_eq!(config.session.stop_timeout_ms, 5000);
        assert_eq!(config.agent.pi_program, "custom-pi");
        assert_eq!(
            config.collect_diagnostics(),
            vec!["session.resume_command_leading_space must be true or false (got string); keeping it off".to_string()]
        );
    }

    #[test]
    fn restore_pane_launch_env_defaults_to_an_empty_list_as_upstream_and_parses() {
        let default_config: Config = toml::from_str("").unwrap();
        assert!(default_config
            .session
            .restore_pane_launch_env
            .names()
            .is_empty());
        assert_eq!(
            default_config.session.restore_pane_launch_env.problem(),
            None
        );
        assert!(Config::default()
            .session
            .restore_pane_launch_env
            .names()
            .is_empty());

        for (value, names) in [
            ("[]", vec![]),
            ("[\"ZDOTDIR\"]", vec!["ZDOTDIR"]),
            ("[\"ZDOTDIR\", \"LANG\"]", vec!["ZDOTDIR", "LANG"]),
            // A repeated name is kept once, in the order of its first mention.
            ("[\"LANG\", \"ZDOTDIR\", \"LANG\"]", vec!["LANG", "ZDOTDIR"]),
            // A name is exact: no case folding, no pattern.
            ("[\"zdotdir\", \"Z*\"]", vec!["zdotdir", "Z*"]),
        ] {
            let config: Config =
                toml::from_str(&format!("[session]\nrestore_pane_launch_env = {value}\n")).unwrap();
            assert_eq!(
                config.session.restore_pane_launch_env.names(),
                names.as_slice(),
                "{value}"
            );
            assert!(config.collect_diagnostics().is_empty(), "{value}");
        }
    }

    /// A wrong value is that key's problem alone, and the list stays empty. If it were a parse error, herdr would fall back to
    /// the defaults for every setting in the file, and one of them can be the program name it detects the Pi agent by.
    #[test]
    fn a_bad_restore_pane_launch_env_value_parses_empty_and_is_reported_as_a_diagnostic() {
        for (value, problem) in [
            (
                "\"ZDOTDIR\"",
                "session.restore_pane_launch_env must be a list of environment variable names (got string); keeping it empty",
            ),
            (
                "true",
                "session.restore_pane_launch_env must be a list of environment variable names (got boolean); keeping it empty",
            ),
            (
                "1",
                "session.restore_pane_launch_env must be a list of environment variable names (got integer); keeping it empty",
            ),
            (
                "{ ZDOTDIR = \"/a\" }",
                "session.restore_pane_launch_env must be a list of environment variable names (got table); keeping it empty",
            ),
            (
                "[\"ZDOTDIR\", 1]",
                "session.restore_pane_launch_env must hold only strings (found integer); keeping it empty",
            ),
            // One bad name makes the whole list empty: a half-applied allowlist is no allowlist anyone wrote.
            (
                "[\"ZDOTDIR\", \"\"]",
                "session.restore_pane_launch_env holds \"\", which is not a variable name (a name is not empty and holds no '=' and no NUL byte); keeping it empty",
            ),
            (
                "[\"ZDOTDIR\", \"A=B\"]",
                "session.restore_pane_launch_env holds an entry that starts with \"A=\" (what follows the '=' is not shown), which is not a variable name (a name is not empty and holds no '=' and no NUL byte); keeping it empty",
            ),
            (
                "[\"ZDOTDIR\", \"A\\u0000B\"]",
                "session.restore_pane_launch_env holds \"A\\0B\", which is not a variable name (a name is not empty and holds no '=' and no NUL byte); keeping it empty",
            ),
        ] {
            let toml = format!("[session]\nrestore_pane_launch_env = {value}\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n");
            let config: Config = toml::from_str(&toml)
                .unwrap_or_else(|err| panic!("{value} must not fail the whole config: {err}"));
            assert!(
                config.session.restore_pane_launch_env.names().is_empty(),
                "{value}"
            );
            assert_eq!(config.session.stop_timeout_ms, 5000, "{value}");
            assert_eq!(config.agent.pi_program, "custom-pi", "{value}");
            let diagnostics = config.collect_diagnostics();
            assert_eq!(diagnostics, vec![problem.to_string()], "{value}");
            // `config_diagnostic_summary` words its notice from these phrases: a bad value for this one key must not claim that
            // the defaults are in use.
            assert!(!diagnostics[0].contains("using defaults"), "{diagnostics:?}");
            assert!(
                !diagnostics[0].contains("keeping current config"),
                "{diagnostics:?}"
            );
        }
    }

    #[test]
    fn stop_timeout_preserves_values_for_server_command_resolution() {
        for value in [0, MAX_STOP_WAIT_TIMEOUT_MS + 1, i64::MAX as u64] {
            let toml = format!("[session]\nstop_timeout_ms = {value}\n");
            let config: Config = toml::from_str(&toml).unwrap();
            assert_eq!(config.session.stop_timeout_ms, value);
        }
    }

    #[test]
    fn agent_panel_sort_config_parses_alias_and_defaults() {
        assert_eq!(
            Config::default().ui.agent_panel_sort,
            AgentPanelSortConfig::Spaces
        );

        let toml = r#"
[ui]
agent_panel_sort = "priority"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.agent_panel_sort, AgentPanelSortConfig::Priority);

        let toml = r#"
[ui]
agent_panel_sort = "workspaces"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.agent_panel_sort, AgentPanelSortConfig::Spaces);
    }

    #[test]
    fn agent_panel_scope_config_parses_alias_and_defaults() {
        assert_eq!(
            Config::default().ui.agent_panel_scope,
            AgentPanelScopeConfig::All
        );

        for (value, expected) in [
            ("current", AgentPanelScopeConfig::Current),
            ("current_workspace", AgentPanelScopeConfig::Current),
            ("all", AgentPanelScopeConfig::All),
        ] {
            let toml = format!("[ui]\nagent_panel_scope = \"{value}\"\n");
            let config: Config = toml::from_str(&toml).unwrap();
            assert_eq!(config.ui.agent_panel_scope, expected);
        }
    }

    #[test]
    fn agent_panel_modes_parse_a_two_mode_cycle_and_sanitize_other_values() {
        assert_eq!(
            Config::default().ui.agent_panel_modes,
            AgentPanelModeConfig::ALL
        );

        let two_modes: Config = toml::from_str(
            r#"
[ui]
agent_panel_modes = ["priority", "space"]
"#,
        )
        .unwrap();
        assert_eq!(
            two_modes.ui.agent_panel_modes,
            [AgentPanelModeConfig::Priority, AgentPanelModeConfig::Space]
        );

        let sanitized: Config = toml::from_str(
            r#"
[ui]
agent_panel_modes = ["space", "unknown", "priority", "space", "grouped", "priority"]
"#,
        )
        .unwrap();
        assert_eq!(
            sanitized.ui.agent_panel_modes,
            [
                AgentPanelModeConfig::Space,
                AgentPanelModeConfig::Priority,
                AgentPanelModeConfig::Grouped,
            ]
        );

        for values in ["[]", "[\"unknown\"]"] {
            let toml = format!("[ui]\nagent_panel_modes = {values}\n");
            let config: Config = toml::from_str(&toml).unwrap();
            assert_eq!(config.ui.agent_panel_modes, AgentPanelModeConfig::ALL);
        }
    }

    #[test]
    fn status_indicator_style_defaults_to_dots_and_parses_symbols() {
        assert_eq!(
            Config::default().ui.status_indicators,
            StatusIndicatorStyle::Dots
        );

        let config: Config = toml::from_str(
            r#"
[ui]
status_indicators = "symbols"
"#,
        )
        .unwrap();
        assert_eq!(config.ui.status_indicators, StatusIndicatorStyle::Symbols);
    }

    #[test]
    fn pane_borders_legacy_booleans_map_to_modes() {
        let enabled: Config = toml::from_str("[ui]\npane_borders = true").unwrap();
        assert_eq!(enabled.ui.pane_borders, PaneBordersConfig::Auto);

        let disabled: Config = toml::from_str("[ui]\npane_borders = false").unwrap();
        assert_eq!(disabled.ui.pane_borders, PaneBordersConfig::Off);

        let auto: Config = toml::from_str("[ui]\npane_borders = \"auto\"").unwrap();
        assert_eq!(auto.ui.pane_borders, PaneBordersConfig::Auto);

        let off: Config = toml::from_str("[ui]\npane_borders = \"off\"").unwrap();
        assert_eq!(off.ui.pane_borders, PaneBordersConfig::Off);

        let unknown = toml::from_str::<Config>("[ui]\npane_borders = \"framed\"")
            .unwrap_err()
            .to_string();
        assert!(unknown.contains("\"auto\", \"always\", \"off\", or a legacy boolean"));

        let wrong_type = toml::from_str::<Config>("[ui]\npane_borders = 3")
            .unwrap_err()
            .to_string();
        assert!(wrong_type.contains("\"auto\", \"always\", \"off\", or a legacy boolean"));
    }

    #[test]
    fn pane_scrollbars_accepts_booleans_strings_and_the_show_scrollbar_alias() {
        fn parse(key: &str, value: &str) -> ScrollbarMode {
            toml::from_str::<Config>(&format!("[ui]\n{key} = {value}\n"))
                .expect("scrollbar mode should parse")
                .ui
                .pane_scrollbars
        }

        assert_eq!(Config::default().ui.pane_scrollbars, ScrollbarMode::Always);
        // Upstream's own bool spelling must keep meaning exactly what it meant when this key was
        // a bool. This is the default-preservation guarantee, not a nicety.
        assert_eq!(parse("pane_scrollbars", "true"), ScrollbarMode::Always);
        assert_eq!(parse("pane_scrollbars", "false"), ScrollbarMode::Never);
        assert_eq!(
            parse("pane_scrollbars", "\"always\""),
            ScrollbarMode::Always
        );
        assert_eq!(parse("pane_scrollbars", "\"never\""), ScrollbarMode::Never);
        // The capability upstream's bool cannot express, which is why the fork carries this key.
        assert_eq!(parse("pane_scrollbars", "\"auto\""), ScrollbarMode::Auto);
        // The alias is what live configs written before the rename still say. Dropping it as
        // tidy-up would silently revert those users to `always`.
        assert_eq!(parse("show_scrollbar", "\"auto\""), ScrollbarMode::Auto);
        assert_eq!(parse("show_scrollbar", "\"never\""), ScrollbarMode::Never);
        assert_eq!(parse("show_scrollbar", "true"), ScrollbarMode::Always);
        assert_eq!(parse("show_scrollbar", "false"), ScrollbarMode::Never);

        let unknown = toml::from_str::<Config>("[ui]\npane_scrollbars = \"sometimes\"")
            .unwrap_err()
            .to_string();
        assert!(
            unknown.contains("\"always\", \"auto\", \"never\", or a legacy boolean"),
            "a typo must name the accepted values: {unknown}"
        );
    }

    #[test]
    fn pane_scrollbars_rejects_the_canonical_key_and_its_alias_together() {
        // Ambiguity must fail loudly rather than silently picking one: a config carrying both
        // spellings is the user's to resolve, not ours to guess.
        let err = toml::from_str::<Config>(
            "[ui]\npane_scrollbars = \"always\"\nshow_scrollbar = \"auto\"\n",
        )
        .expect_err("both spellings must be rejected");
        assert!(
            err.to_string().contains("duplicate field"),
            "expected a duplicate-field error, got: {err}"
        );
    }

    #[test]
    fn pane_appearance_defaults_and_parse() {
        let default_config = Config::default();
        assert_eq!(default_config.ui.pane_borders, PaneBordersConfig::Auto);
        assert!(default_config.ui.pane_outer_borders);
        // Widened from `assert!` because this key is a tri-state in the fork. The TOML fixture
        // below deliberately keeps upstream's `pane_scrollbars = false` spelling, so this test
        // doubles as the back-compat check.
        assert_eq!(default_config.ui.pane_scrollbars, ScrollbarMode::Always);
        assert!(default_config.ui.pane_gaps);
        assert!(!default_config.ui.show_agent_labels_on_pane_borders);
        assert!(!default_config.ui.hide_tab_bar_when_single_tab);
        assert_eq!(
            default_config.ui.tab_bar_position,
            TabBarPositionConfig::Top
        );
        assert!(!default_config.ui.tab_bar_wrap);
        assert!(default_config.ui.tab_bar_right.is_empty());
        assert_eq!(default_config.ui.tab_bar_right_separator, " ");

        let toml = r#"
[ui]
pane_borders = "always"
pane_outer_borders = false
pane_scrollbars = false
pane_gaps = true
show_agent_labels_on_pane_borders = true
hide_tab_bar_when_single_tab = true
tab_bar_position = "bottom"
tab_bar_wrap = true
tab_bar_right = [
  { type = "zoom" },
  { type = "hostname" },
  { type = "datetime", format = "%H:%M" },
  { type = "text", text = "prod" },
  { type = "command", command = "status.sh", interval_seconds = 10, timeout_seconds = 3 },
]
tab_bar_right_separator = " · "
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.pane_borders, PaneBordersConfig::Always);
        assert!(!config.ui.pane_outer_borders);
        assert_eq!(config.ui.pane_scrollbars, ScrollbarMode::Never);
        assert!(config.ui.pane_gaps);
        assert!(config.ui.show_agent_labels_on_pane_borders);
        assert!(config.ui.hide_tab_bar_when_single_tab);
        assert_eq!(config.ui.tab_bar_position, TabBarPositionConfig::Bottom);
        assert!(config.ui.tab_bar_wrap);
        assert_eq!(config.ui.tab_bar_right.len(), 5);
        assert!(matches!(
            config.ui.tab_bar_right[1],
            TabBarRightEntryConfig::Hostname
        ));
        assert_eq!(config.ui.tab_bar_right_separator, " · ");
    }

    #[test]
    fn worktrees_directory_defaults_and_parses() {
        let default_config = Config::default();
        assert_eq!(default_config.worktrees.directory, "~/.herdr/worktrees");

        let toml = r#"
[worktrees]
directory = "~/Projects/herdr-worktrees"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.worktrees.directory, "~/Projects/herdr-worktrees");
    }

    #[test]
    fn prompt_new_tab_name_defaults_on_and_parses() {
        let default_config = Config::default();
        assert!(default_config.ui.prompt_new_tab_name);

        let toml = r#"
[ui]
prompt_new_tab_name = false
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(!config.ui.prompt_new_tab_name);
    }

    #[test]
    fn tab_agent_status_defaults_off_and_parses() {
        let default_config = Config::default();
        assert!(!default_config.ui.tab_agent_status);

        let toml = r#"
[ui]
tab_agent_status = true
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(config.ui.tab_agent_status);
    }

    #[test]
    fn tab_agent_context_defaults_off_and_parses() {
        let default_config = Config::default();
        assert!(!default_config.ui.tab_agent_context);

        let toml = r#"
[ui]
tab_agent_context = true
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(config.ui.tab_agent_context);
    }

    #[test]
    fn resize_hidden_panes_defaults_on_and_parses() {
        let default_config = Config::default();
        assert!(default_config.ui.resize_hidden_panes);

        let toml = r#"
[ui]
resize_hidden_panes = false
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(!config.ui.resize_hidden_panes);
    }

    #[test]
    fn tab_close_button_defaults_off_and_parses() {
        let default_config = Config::default();
        assert!(!default_config.ui.tab_close_button);

        let toml = r#"
[ui]
tab_close_button = true
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(config.ui.tab_close_button);
    }

    #[test]
    fn tab_close_button_modifier_defaults_to_alt_and_parses_combinations() {
        use crossterm::event::KeyModifiers;

        assert_eq!(
            Config::default().ui.tab_close_button_modifier.modifiers(),
            KeyModifiers::ALT,
            "the default reproduces the hardcoded modifier this key replaced"
        );

        let modifier = |value: &str| {
            toml::from_str::<Config>(&format!("[ui]\ntab_close_button_modifier = \"{value}\"\n"))
                .map(|config| config.ui.tab_close_button_modifier.modifiers())
        };
        assert_eq!(modifier("option").unwrap(), KeyModifiers::ALT);
        assert_eq!(modifier("CONTROL").unwrap(), KeyModifiers::CONTROL);
        assert_eq!(modifier("shift").unwrap(), KeyModifiers::SHIFT);
        assert_eq!(
            modifier("ctrl + shift").unwrap(),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT
        );

        // Mouse reporting cannot encode these, so accepting them would configure a gesture that
        // can never fire. They must fail at parse time, where the user sees it.
        for rejected in ["cmd", "command", "super", "meta", "hyper", "", "ctrl+cmd"] {
            assert!(modifier(rejected).is_err(), "{rejected:?} must be rejected");
        }
    }

    #[test]
    fn prompt_new_workspace_name_defaults_off_and_parses() {
        let default_config = Config::default();
        assert!(!default_config.ui.prompt_new_workspace_name);

        let toml = r#"
[ui]
prompt_new_workspace_name = true
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(config.ui.prompt_new_workspace_name);
    }

    #[test]
    fn reveal_hidden_cursor_for_cjk_ime_default_off_and_parse() {
        let default_config = Config::default();
        assert!(!default_config.experimental.reveal_hidden_cursor_for_cjk_ime);

        let toml = r#"
[experimental]
reveal_hidden_cursor_for_cjk_ime = true
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(config.experimental.reveal_hidden_cursor_for_cjk_ime);
    }

    #[test]
    fn switch_ascii_input_source_in_prefix_default_off_and_parse() {
        let default_config = Config::default();
        assert!(
            !default_config
                .experimental
                .switch_ascii_input_source_in_prefix
        );

        let toml = r#"
[experimental]
switch_ascii_input_source_in_prefix = true
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(config.experimental.switch_ascii_input_source_in_prefix);
    }

    #[test]
    fn cjk_ime_cursor_shape_default_steady_block_and_parse() {
        let default_config = Config::default();
        assert_eq!(
            default_config.experimental.cjk_ime_cursor_shape,
            ImeCursorShape::SteadyBlock
        );

        let toml = r#"
[experimental]
cjk_ime_cursor_shape = "bar"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(
            config.experimental.cjk_ime_cursor_shape,
            ImeCursorShape::Bar
        );
    }

    #[test]
    fn cjk_ime_agents_default_empty_and_parse() {
        let default_config = Config::default();
        assert!(default_config.experimental.cjk_ime_agents.is_empty());

        let toml = r#"
[experimental]
cjk_ime_agents = ["claude", "codex"]
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(
            config.experimental.cjk_ime_agents,
            vec!["claude".to_string(), "codex".to_string()]
        );
    }

    #[test]
    fn sidebar_bounds_default_and_parse() {
        let default_config = Config::default();
        assert_eq!(default_config.ui.sidebar_min_width, 18);
        assert_eq!(default_config.ui.sidebar_max_width, 36);
        assert_eq!(
            default_config.ui.mobile_width_threshold,
            DEFAULT_MOBILE_WIDTH_THRESHOLD
        );

        let toml = r#"
[ui]
sidebar_min_width = 12
sidebar_max_width = 80
mobile_width_threshold = 96
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.sidebar_min_width, 12);
        assert_eq!(config.ui.sidebar_max_width, 80);
        assert_eq!(config.ui.mobile_width_threshold, 96);
    }

    #[test]
    fn sidebar_start_collapsed_defaults_off_and_parses_on() {
        let default_config = Config::default();
        assert!(!default_config.ui.sidebar_start_collapsed);

        let toml = r#"
[ui]
sidebar_start_collapsed = true
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(config.ui.sidebar_start_collapsed);
    }

    #[test]
    fn sidebar_collapsed_mode_defaults_compact_and_parses_hidden() {
        let default_config = Config::default();
        assert_eq!(
            default_config.ui.sidebar_collapsed_mode,
            SidebarCollapsedModeConfig::Compact
        );

        let toml = r#"
[ui]
sidebar_collapsed_mode = "hidden"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(
            config.ui.sidebar_collapsed_mode,
            SidebarCollapsedModeConfig::Hidden
        );
    }

    #[test]
    fn validated_sidebar_bounds_rejects_inverted() {
        assert_eq!(validated_sidebar_bounds(18, 36), Some((18, 36)));
        assert_eq!(validated_sidebar_bounds(20, 20), Some((20, 20)));
        assert_eq!(validated_sidebar_bounds(0, u16::MAX), Some((0, u16::MAX)));
        assert_eq!(validated_sidebar_bounds(50, 30), None);
        assert_eq!(validated_sidebar_bounds(u16::MAX, 0), None);
    }

    #[test]
    fn mouse_capture_default_on_and_parse() {
        let default_config = Config::default();
        assert!(default_config.ui.mouse_capture);

        let toml = r#"
[ui]
mouse_capture = false
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(!config.ui.mouse_capture);
    }

    #[test]
    fn copy_on_select_default_on_and_parse() {
        let default_config = Config::default();
        assert!(default_config.ui.copy_on_select);

        let toml = r#"
[ui]
copy_on_select = false
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(!config.ui.copy_on_select);
    }

    #[test]
    fn right_click_passthrough_modifier_defaults_off_and_parses() {
        let default_config = Config::default();
        assert_eq!(default_config.ui.right_click_passthrough_modifiers(), None);

        for value in ["", "off", "none", "disabled"] {
            let toml = format!(
                r#"
[ui]
right_click_passthrough_modifier = "{value}"
"#
            );
            let config: Config = toml::from_str(&toml).unwrap();
            assert_eq!(
                config.ui.right_click_passthrough_modifiers(),
                None,
                "value {value:?} should disable passthrough"
            );
        }

        for (value, expected) in [
            ("ctrl", KeyModifiers::CONTROL),
            ("control", KeyModifiers::CONTROL),
            ("alt", KeyModifiers::ALT),
            ("option", KeyModifiers::ALT),
            ("cmd", KeyModifiers::SUPER),
            ("command", KeyModifiers::SUPER),
            ("super", KeyModifiers::SUPER),
            ("meta", KeyModifiers::META),
            ("hyper", KeyModifiers::HYPER),
        ] {
            let toml = format!(
                r#"
[ui]
right_click_passthrough_modifier = "{value}"
"#
            );
            let config: Config = toml::from_str(&toml).unwrap();
            assert_eq!(
                config.ui.right_click_passthrough_modifiers(),
                Some(expected),
                "value {value:?} should parse"
            );
        }

        let toml = r#"
[ui]
right_click_passthrough_modifier = "cmd+alt"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(
            config.ui.right_click_passthrough_modifiers(),
            Some(KeyModifiers::SUPER | KeyModifiers::ALT)
        );
    }

    #[test]
    fn right_click_passthrough_modifier_rejects_shift() {
        for value in ["shift", "shift+ctrl", "ctrl+", "ctrl++alt", "banana"] {
            let toml = format!(
                r#"
[ui]
right_click_passthrough_modifier = "{value}"
"#
            );
            assert!(
                toml::from_str::<Config>(&toml).is_err(),
                "value {value:?} should be rejected"
            );
        }
    }

    #[test]
    fn redraw_on_focus_gained_default_on_and_parse() {
        let default_config = Config::default();
        assert!(default_config.ui.redraw_on_focus_gained);

        let toml = r#"
[ui]
redraw_on_focus_gained = false
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(!config.ui.redraw_on_focus_gained);
    }

    #[test]
    fn mouse_scroll_lines_defaults_to_three_and_parses() {
        let default_config = Config::default();
        assert_eq!(
            default_config.ui.mouse_scroll_lines(),
            DEFAULT_MOUSE_SCROLL_LINES
        );

        let toml = r#"
[ui]
mouse_scroll_lines = 1
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.mouse_scroll_lines(), 1);
    }

    #[test]
    fn mouse_scroll_lines_rejects_zero() {
        let toml = r#"
[ui]
mouse_scroll_lines = 0
"#;
        assert!(toml::from_str::<Config>(toml).is_err());
    }

    #[test]
    fn toast_config_parses() {
        let toml = r#"
[ui.toast]
delivery = "terminal"
delay_seconds = 2

[ui.toast.herdr]
position = "top-left"

[ui.toast.clipboard]
enabled = false
position = "top-center"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.toast.delivery, ToastDelivery::Terminal);
        assert_eq!(config.ui.toast.delay_seconds, 2);
        assert_eq!(config.ui.toast.herdr.position, ToastHerdrPosition::TopLeft);
        assert!(!config.ui.toast.clipboard.enabled);
        assert_eq!(
            config.ui.toast.clipboard.position,
            ToastClipboardPosition::TopCenter
        );
    }

    #[test]
    fn toast_config_defaults_preserve_existing_behavior_with_delay() {
        let config = Config::default();
        assert_eq!(config.ui.toast.delivery, ToastDelivery::Off);
        assert_eq!(config.ui.toast.delay_seconds, 1);
        assert_eq!(
            config.ui.toast.herdr.position,
            ToastHerdrPosition::BottomRight
        );
        assert!(config.ui.toast.clipboard.enabled);
        assert_eq!(
            config.ui.toast.clipboard.position,
            ToastClipboardPosition::BottomCenter
        );
    }

    #[test]
    fn toast_config_parses_system_delivery() {
        let toml = r#"
[ui.toast]
delivery = "system"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.toast.delivery, ToastDelivery::System);
    }

    #[test]
    fn toast_config_legacy_enabled_true_maps_to_herdr() {
        let toml = r#"
[ui.toast]
enabled = true
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.toast.delivery, ToastDelivery::Herdr);
    }

    #[test]
    fn toast_config_legacy_enabled_false_maps_to_off() {
        let toml = r#"
[ui.toast]
enabled = false
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.toast.delivery, ToastDelivery::Off);
    }

    #[test]
    fn toast_config_delivery_wins_over_legacy_enabled() {
        let toml = r#"
[ui.toast]
enabled = true
delivery = "terminal"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ui.toast.delivery, ToastDelivery::Terminal);
    }

    #[test]
    fn toast_config_rejects_unbounded_delay() {
        let toml = format!(
            r#"
[ui.toast]
delay_seconds = {}
"#,
            MAX_TOAST_DELAY_SECONDS + 1
        );

        let error = toml::from_str::<Config>(&toml).unwrap_err().to_string();

        assert!(error.contains("ui.toast.delay_seconds must be between 0 and 3600"));
    }

    #[test]
    fn missing_onboarding_shows_setup() {
        let config = Config::default();
        assert!(config.should_show_onboarding());
    }

    #[test]
    fn onboarding_false_skips_setup() {
        let config: Config = toml::from_str("onboarding = false").unwrap();
        assert!(!config.should_show_onboarding());
    }

    #[test]
    fn server_headless_size_defaults_and_parses() {
        let default_config = Config::default();
        assert_eq!(
            default_config.server.headless_cols,
            crate::config::DEFAULT_HEADLESS_COLS
        );
        assert_eq!(
            default_config.server.headless_rows,
            crate::config::DEFAULT_HEADLESS_ROWS
        );

        let config: Config = toml::from_str(
            r#"[server]
headless_cols = 160
headless_rows = 50
"#,
        )
        .unwrap();
        assert_eq!(config.server.headless_cols, 160);
        assert_eq!(config.server.headless_rows, 50);

        let invalid: Config = toml::from_str(
            r#"[server]
headless_cols = 0
headless_rows = 50
"#,
        )
        .unwrap();
        assert!(invalid.invalid_headless_size_diagnostic().is_some());
        assert_eq!(
            invalid.headless_size(),
            (
                crate::config::DEFAULT_HEADLESS_COLS,
                crate::config::DEFAULT_HEADLESS_ROWS
            )
        );
    }

    #[test]
    fn advanced_defaults_include_scrollback_limit_bytes() {
        let config = Config::default();
        assert_eq!(
            config.advanced.scrollback_limit_bytes,
            DEFAULT_SCROLLBACK_LIMIT_BYTES
        );
    }

    #[test]
    fn pane_history_persistence_is_opt_in() {
        assert!(!Config::default().experimental.pane_history);

        let toml = r#"
[experimental]
pane_history = true
"#;
        let config: Config = toml::from_str(toml).unwrap();

        assert!(config.experimental.pane_history);
    }

    #[test]
    fn kitty_graphics_default_on_with_stable_opt_out() {
        assert!(Config::default().kitty_graphics_enabled());

        let config: Config = toml::from_str(
            r#"
[terminal]
kitty_graphics = false
"#,
        )
        .unwrap();
        assert!(!config.kitty_graphics_enabled());
    }

    #[test]
    fn legacy_experimental_kitty_graphics_setting_remains_compatible() {
        let disabled: Config = toml::from_str(
            r#"
[experimental]
kitty_graphics = false
"#,
        )
        .unwrap();
        assert!(!disabled.kitty_graphics_enabled());

        let stable_setting_wins: Config = toml::from_str(
            r#"
[terminal]
kitty_graphics = false

[experimental]
kitty_graphics = true
"#,
        )
        .unwrap();
        assert!(!stable_setting_wins.kitty_graphics_enabled());
    }

    #[test]
    fn experimental_config_parses() {
        let toml = r#"
[experimental]
allow_nested = true
kitty_graphics = true
pane_history = true
switch_ascii_input_source_in_prefix = true
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert!(config.experimental.allow_nested);
        assert_eq!(config.experimental.kitty_graphics, Some(true));
        assert!(config.kitty_graphics_enabled());
        assert!(config.experimental.pane_history);
        assert!(config.experimental.switch_ascii_input_source_in_prefix);
    }

    #[test]
    fn advanced_config_parses() {
        let toml = r#"
[advanced]
scrollback_limit_bytes = 12345
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.advanced.scrollback_limit_bytes, 12345);
    }

    #[test]
    fn advanced_legacy_scrollback_lines_alias_parses() {
        let toml = r#"
[advanced]
scrollback_lines = 12345
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.advanced.scrollback_limit_bytes, 12345);
    }
}

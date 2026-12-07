use std::path::{Path, PathBuf};

use tracing::warn;

use super::{model::LoadedConfig, Config, CONFIG_PATH_ENV_VAR};

const KNOWN_TOP_LEVEL_CONFIG_KEYS: &[&str] = &[
    "advanced",
    "agent",
    "experimental",
    "keys",
    "onboarding",
    "remote",
    "server",
    "session",
    "terminal",
    "theme",
    "ui",
    "update",
    "worktrees",
];

pub fn app_dir_name() -> &'static str {
    if cfg!(debug_assertions) {
        "herdr-dev"
    } else {
        "herdr"
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(dir).join(app_dir_name());
    }
    platform_config_dir()
}

pub fn state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_STATE_HOME") {
        return PathBuf::from(dir).join(app_dir_name());
    }
    platform_state_dir()
}

#[cfg(windows)]
fn platform_config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("APPDATA") {
        return PathBuf::from(dir).join(app_dir_name());
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return PathBuf::from(profile)
            .join("AppData")
            .join("Roaming")
            .join(app_dir_name());
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(format!(".config/{}", app_dir_name()));
    }
    std::env::temp_dir().join(app_dir_name())
}

#[cfg(not(windows))]
fn platform_config_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        PathBuf::from(home).join(format!(".config/{}", app_dir_name()))
    } else {
        std::env::temp_dir().join(app_dir_name())
    }
}

#[cfg(windows)]
fn platform_state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(dir).join(app_dir_name());
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return PathBuf::from(profile)
            .join("AppData")
            .join("Local")
            .join(app_dir_name());
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(format!(".local/state/{}", app_dir_name()));
    }
    std::env::temp_dir().join(format!("{}-state", app_dir_name()))
}

#[cfg(not(windows))]
fn platform_state_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        PathBuf::from(home).join(format!(".local/state/{}", app_dir_name()))
    } else {
        std::env::temp_dir().join(format!("{}-state", app_dir_name()))
    }
}

/// Normalize UTF-8 byte-order marks in config text.
///
/// TOML tolerates a single BOM at the very start of the document, but a BOM at
/// the start of a later line makes the parser reject the whole file. A
/// line-oriented edit can displace a leading BOM into the middle of the file,
/// so drop line-start BOMs that the TOML parser actually rejects. A U+FEFF that
/// is valid string data is kept, because its parse error would not point at it.
fn normalize_utf8_bom(content: &str) -> String {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    if !content.contains('\u{feff}') {
        return content.to_owned();
    }

    let mut normalized = content.to_owned();
    while let Err(error) = normalized.parse::<toml::Value>() {
        let Some(span) = error.span() else {
            break;
        };
        if normalized.get(span.clone()) != Some("\u{feff}") {
            break;
        }
        normalized.replace_range(span, "");
    }
    normalized
}

pub(super) fn read_optional_config(path: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(content) => Ok(Some(normalize_utf8_bom(&content))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

impl Config {
    pub fn load() -> LoadedConfig {
        let path = config_path();
        let content = match read_optional_config(&path) {
            Ok(Some(content)) => content,
            Ok(None) => {
                return LoadedConfig {
                    config: Self::default(),
                    diagnostics: Vec::new(),
                    invalid_sections: Vec::new(),
                };
            }
            Err(err) => {
                warn!(err = %err, "config read error, using defaults");
                return LoadedConfig {
                    config: Self::default(),
                    diagnostics: vec![format!("config read error: {err}; using defaults")],
                    invalid_sections: Vec::new(),
                };
            }
        };

        match deserialize_with_ignored::<Config, _>(toml::Deserializer::new(&content)) {
            Ok((config, ignored_keys)) => {
                let (unknown_sections, mut diagnostics) =
                    unknown_top_level_sections_from_str(&content);
                diagnostics.extend(unknown_config_key_diagnostics(
                    ignored_keys
                        .into_iter()
                        .filter(|path| {
                            !matches!(path.as_slice(), [ConfigKeyPathSegment::Key(key)] if unknown_sections.contains(key))
                        })
                        .collect(),
                    None,
                ));
                diagnostics.extend(config.collect_diagnostics());
                LoadedConfig {
                    config,
                    diagnostics,
                    invalid_sections: Vec::new(),
                }
            }
            Err(err) => {
                warn!(err = %err, "config parse error, using defaults");
                LoadedConfig {
                    config: Self::default(),
                    diagnostics: vec![format!("config parse error: {err}; using defaults")],
                    invalid_sections: Vec::new(),
                }
            }
        }
    }
}

pub(super) fn resolve_config_relative_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }

    config_path()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(path)
}

pub fn config_path() -> PathBuf {
    if let Ok(path) = std::env::var(CONFIG_PATH_ENV_VAR) {
        return PathBuf::from(path);
    }
    config_dir().join("config.toml")
}

pub fn config_diagnostic_summary(diagnostics: &[String]) -> Option<String> {
    if diagnostics.is_empty() {
        return None;
    }

    let target = config_path()
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml")
        .to_string();
    let read_error = diagnostics
        .iter()
        .any(|diagnostic| diagnostic.starts_with("config read error:"));
    let impact = if diagnostics
        .iter()
        .any(|diagnostic| diagnostic.contains("using defaults"))
    {
        if read_error {
            " unreadable; using defaults"
        } else {
            " invalid; using defaults"
        }
    } else if diagnostics
        .iter()
        .any(|diagnostic| diagnostic.contains("keeping current config"))
    {
        if read_error {
            " unreadable; keeping current config"
        } else {
            " invalid; keeping current config"
        }
    } else if diagnostics
        .iter()
        .all(|diagnostic| diagnostic.starts_with("unknown config key "))
    {
        " has unknown keys"
    } else {
        ""
    };

    Some(format!("{target}{impact}; herdr config check"))
}

/// The `[session] log_retained_files` setting, read straight from the config file for the logger. Logging starts before
/// `Config::load` runs (and its first write can already rotate a log), so the loaded config arrives too late. A missing or
/// unreadable file, a file that does not parse, or a missing key all give the default (0, upstream's behaviour); a bad
/// value gets the same reading as in the loaded config, whose diagnostics report it. A file that is valid TOML but
/// fails another key's type check still gives the configured value here, although `Config::load` then uses the
/// defaults for every setting: the logs matter most when the config is broken.
pub fn startup_log_retained_files() -> usize {
    let Ok(Some(content)) = read_optional_config(&config_path()) else {
        return crate::logging::LogRetention::default().files();
    };
    content
        .parse::<toml::Value>()
        .ok()
        .and_then(|value| {
            value
                .get("session")?
                .get("log_retained_files")
                .map(crate::logging::LogRetention::from_value)
        })
        .unwrap_or_default()
        .files()
}

pub fn load_live_config() -> Result<LoadedConfig, Vec<String>> {
    let path = config_path();
    let content = match read_optional_config(&path) {
        Ok(Some(content)) => content,
        Ok(None) => {
            return Ok(LoadedConfig {
                config: Config::default(),
                diagnostics: Vec::new(),
                invalid_sections: Vec::new(),
            });
        }
        Err(err) => {
            return Err(vec![format!(
                "config read error: {err}; keeping current config"
            )]);
        }
    };
    load_live_config_from_str(&content)
}

fn load_live_config_from_str(content: &str) -> Result<LoadedConfig, Vec<String>> {
    let value = content
        .parse::<toml::Value>()
        .map_err(|err| vec![format!("config parse error: {err}; keeping current config")])?;
    let table = value.as_table().ok_or_else(|| {
        vec![
            "config parse error: top-level config must be a table; keeping current config"
                .to_string(),
        ]
    })?;

    let mut config = Config::default();
    let mut diagnostics = unknown_top_level_section_diagnostics(table);
    diagnostics.extend(unknown_top_level_config_key_diagnostics(table));
    let mut invalid_sections = Vec::new();

    if let Some(value) = table.get("onboarding") {
        match value.clone().try_into::<Option<bool>>() {
            Ok(onboarding) => config.onboarding = onboarding,
            Err(err) => diagnostics.push(format!(
                "invalid onboarding setting: {err}; keeping current onboarding state"
            )),
        }
    }

    load_live_section(
        table,
        "theme",
        "theme config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.theme = section,
    );
    load_live_section(
        table,
        "keys",
        "keybinding config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.keys = section,
    );
    load_live_section(
        table,
        "terminal",
        "terminal config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.terminal = section,
    );
    load_live_section(
        table,
        "agent",
        "agent config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.agent = section,
    );
    load_live_section(
        table,
        "session",
        "session config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.session = section,
    );
    load_live_section(
        table,
        "server",
        "server config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.server = section,
    );
    load_live_section(
        table,
        "update",
        "update config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.update = section,
    );
    load_live_section(
        table,
        "ui",
        "ui config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.ui = section,
    );
    load_live_section(
        table,
        "advanced",
        "advanced config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.advanced = section,
    );
    load_live_section(
        table,
        "worktrees",
        "worktree config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.worktrees = section,
    );
    load_live_section(
        table,
        "experimental",
        "experimental config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.experimental = section,
    );
    load_live_section(
        table,
        "remote",
        "remote config",
        &mut diagnostics,
        &mut invalid_sections,
        |section| config.remote = section,
    );

    diagnostics.extend(config.theme.diagnostics());
    diagnostics.extend(
        config
            .session
            .log_retained_files
            .problem()
            .map(str::to_string),
    );
    diagnostics.extend(
        config
            .session
            .close_pane_when_resumed_agent_exits
            .problem()
            .map(str::to_string),
    );
    diagnostics.extend(
        config
            .session
            .skip_ended_agent_panes_on_restore
            .problem()
            .map(str::to_string),
    );
    diagnostics.extend(
        config
            .session
            .restore_pane_launch_env
            .problem()
            .map(str::to_string),
    );
    diagnostics.extend(
        config
            .session
            .resume_command_leading_space
            .problem()
            .map(str::to_string),
    );

    Ok(LoadedConfig {
        config,
        diagnostics,
        invalid_sections,
    })
}

fn unknown_top_level_sections_from_str(content: &str) -> (Vec<String>, Vec<String>) {
    let Ok(value) = content.parse::<toml::Value>() else {
        return (Vec::new(), Vec::new());
    };
    let Some(table) = value.as_table() else {
        return (Vec::new(), Vec::new());
    };

    let mut keys = Vec::new();
    let mut diagnostics = Vec::new();
    for (key, value) in table {
        if let Some(diagnostic) = unknown_top_level_section_diagnostic(key, value) {
            keys.push(key.clone());
            diagnostics.push(diagnostic);
        }
    }
    (keys, diagnostics)
}

fn unknown_top_level_section_diagnostics(
    table: &toml::map::Map<String, toml::Value>,
) -> Vec<String> {
    table
        .iter()
        .filter_map(|(key, value)| unknown_top_level_section_diagnostic(key, value))
        .collect()
}

fn unknown_top_level_section_diagnostic(key: &str, value: &toml::Value) -> Option<String> {
    if KNOWN_TOP_LEVEL_CONFIG_KEYS.contains(&key) {
        return None;
    }

    let header = if value.is_table() {
        format!("[{key}]")
    } else if value
        .as_array()
        .is_some_and(|items| !items.is_empty() && items.iter().all(toml::Value::is_table))
    {
        format!("[[{key}]]")
    } else {
        return None;
    };

    if key == "toast" {
        Some(format!(
            "unknown config section {header}; did you mean [ui.toast]? ignoring section"
        ))
    } else {
        Some(format!("unknown config section {header}; ignoring section"))
    }
}

fn unknown_top_level_config_key_diagnostics(
    table: &toml::map::Map<String, toml::Value>,
) -> Vec<String> {
    let paths = table
        .iter()
        .filter(|(key, value)| {
            !KNOWN_TOP_LEVEL_CONFIG_KEYS.contains(&key.as_str())
                && unknown_top_level_section_diagnostic(key, value).is_none()
        })
        .map(|(key, _)| vec![ConfigKeyPathSegment::Key(key.clone())])
        .collect();
    unknown_config_key_diagnostics(paths, None)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ConfigKeyPathSegment {
    Key(String),
    Index(usize),
}

fn config_key_path(path: &serde_ignored::Path<'_>) -> Vec<ConfigKeyPathSegment> {
    fn visit(path: &serde_ignored::Path<'_>, segments: &mut Vec<ConfigKeyPathSegment>) {
        match path {
            serde_ignored::Path::Root => {}
            serde_ignored::Path::Seq { parent, index } => {
                visit(parent, segments);
                segments.push(ConfigKeyPathSegment::Index(*index));
            }
            serde_ignored::Path::Map { parent, key } => {
                visit(parent, segments);
                segments.push(ConfigKeyPathSegment::Key(key.clone()));
            }
            serde_ignored::Path::Some { parent }
            | serde_ignored::Path::NewtypeStruct { parent }
            | serde_ignored::Path::NewtypeVariant { parent } => visit(parent, segments),
        }
    }

    let mut segments = Vec::new();
    visit(path, &mut segments);
    segments
}

fn format_config_key_path(path: &[ConfigKeyPathSegment]) -> String {
    path.iter()
        .map(|segment| match segment {
            ConfigKeyPathSegment::Key(key)
                if !key.is_empty()
                    && key.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
                    }) =>
            {
                key.clone()
            }
            ConfigKeyPathSegment::Key(key) => toml::Value::String(key.clone()).to_string(),
            ConfigKeyPathSegment::Index(index) => index.to_string(),
        })
        .collect::<Vec<_>>()
        .join(".")
}

fn unknown_config_key_diagnostics(
    paths: Vec<Vec<ConfigKeyPathSegment>>,
    section: Option<&str>,
) -> Vec<String> {
    let mut paths: Vec<Vec<ConfigKeyPathSegment>> = paths
        .into_iter()
        .map(|mut path| {
            if let Some(section) = section {
                path.insert(0, ConfigKeyPathSegment::Key(section.to_string()));
            }
            path
        })
        .collect();
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .map(|path| {
            format!(
                "unknown config key {}; ignoring key",
                format_config_key_path(&path)
            )
        })
        .collect()
}

fn deserialize_with_ignored<'de, T, D>(
    deserializer: D,
) -> Result<(T, Vec<Vec<ConfigKeyPathSegment>>), D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    let mut ignored = Vec::new();
    let value = serde_ignored::deserialize(deserializer, |path| {
        ignored.push(config_key_path(&path));
    })?;
    Ok((value, ignored))
}

fn load_live_section<T>(
    table: &toml::map::Map<String, toml::Value>,
    section: &'static str,
    label: &str,
    diagnostics: &mut Vec<String>,
    invalid_sections: &mut Vec<String>,
    apply: impl FnOnce(T),
) where
    T: serde::de::DeserializeOwned,
{
    let Some(value) = table.get(section) else {
        return;
    };

    match deserialize_with_ignored(value.clone()) {
        Ok((section_config, ignored_keys)) => {
            diagnostics.extend(unknown_config_key_diagnostics(ignored_keys, Some(section)));
            apply(section_config);
        }
        Err(err) => {
            diagnostics.push(format!(
                "invalid {label}: {err}; keeping current {section} settings"
            ));
            invalid_sections.push(section.to_string());
        }
    }
}

pub(crate) fn upsert_top_level_bool(content: &str, key: &str, value: bool) -> String {
    let replacement = format!("{key} = {value}");
    let mut lines: Vec<String> = content.lines().map(|line| line.to_string()).collect();
    let mut in_section = false;

    for line in &mut lines {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = true;
            continue;
        }
        if in_section {
            continue;
        }
        if trimmed.starts_with(&format!("{key} ")) || trimmed.starts_with(&format!("{key}=")) {
            *line = replacement.clone();
            return lines.join("\n") + "\n";
        }
    }

    if lines.is_empty() {
        format!("{replacement}\n")
    } else {
        format!("{replacement}\n{}\n", lines.join("\n").trim_end())
    }
}

/// Write a key = value pair in a TOML section (creates section if missing).
pub fn upsert_section_value(content: &str, section: &str, key: &str, value: &str) -> String {
    upsert_section_raw(content, section, key, value)
}

pub fn upsert_section_bool(content: &str, section: &str, key: &str, value: bool) -> String {
    upsert_section_raw(content, section, key, &value.to_string())
}

pub fn remove_section_key(content: &str, section: &str, key: &str) -> String {
    let header = format!("[{section}]");
    let lines: Vec<&str> = content.lines().collect();
    let mut result = Vec::new();
    let mut i = 0;
    let mut in_section = false;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed == header;
            result.push(line.to_string());
            i += 1;
            continue;
        }

        if in_section
            && (trimmed.starts_with(&format!("{key} ")) || trimmed.starts_with(&format!("{key}=")))
        {
            i += 1;
            continue;
        }

        result.push(line.to_string());
        i += 1;
    }

    result.join("\n") + "\n"
}

pub fn remove_keybinding_config_sections(content: &str) -> (String, bool) {
    let mut result = Vec::new();
    let mut removed = false;
    let mut skipping_key_section = false;
    let mut in_table = false;

    for line in content.lines() {
        let trimmed = line.trim();

        if let Some(table_name) = toml_table_header_name(trimmed) {
            in_table = true;
            skipping_key_section = is_keys_table_name(table_name);
            if skipping_key_section {
                removed = true;
                continue;
            }
        } else if skipping_key_section || (!in_table && is_top_level_keys_assignment(trimmed)) {
            removed = true;
            continue;
        }

        result.push(line.to_string());
    }

    let mut updated = result.join("\n");
    if content.ends_with('\n') || !updated.is_empty() {
        updated.push('\n');
    }
    (updated, removed)
}

fn toml_table_header_name(trimmed: &str) -> Option<&str> {
    if let Some(name) = trimmed
        .strip_prefix("[[")
        .and_then(|value| value.strip_suffix("]]"))
    {
        return Some(name.trim());
    }
    trimmed
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .map(str::trim)
}

fn is_keys_table_name(name: &str) -> bool {
    name == "keys" || name.starts_with("keys.")
}

fn is_top_level_keys_assignment(trimmed: &str) -> bool {
    trimmed.starts_with("keys ") || trimmed.starts_with("keys=") || trimmed.starts_with("keys.")
}

fn upsert_section_raw(content: &str, section: &str, key: &str, value: &str) -> String {
    let header = format!("[{section}]");
    let assignment = format!("{key} = {value}");
    let lines: Vec<&str> = content.lines().collect();
    let mut result = Vec::new();
    let mut i = 0;
    let mut found_section = false;
    let mut inserted = false;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed == header {
            found_section = true;
            result.push(line.to_string());
            i += 1;

            while i < lines.len() {
                let current = lines[i];
                let current_trimmed = current.trim();
                if current_trimmed.starts_with('[') && current_trimmed.ends_with(']') {
                    if !inserted {
                        result.push(assignment.clone());
                        inserted = true;
                    }
                    break;
                }

                if current_trimmed.starts_with(&format!("{key} "))
                    || current_trimmed.starts_with(&format!("{key}="))
                {
                    result.push(assignment.clone());
                    inserted = true;
                } else {
                    result.push(current.to_string());
                }
                i += 1;
            }

            continue;
        }

        result.push(line.to_string());
        i += 1;
    }

    if !found_section {
        if !result.is_empty() && !result.last().is_some_and(|line| line.trim().is_empty()) {
            result.push(String::new());
        }
        result.push(header);
        result.push(assignment);
    } else if !inserted {
        result.push(assignment);
    }

    result.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_top_level_bool_replaces_existing_value() {
        let content = "onboarding = true\n[keys]\nprefix = \"ctrl+b\"\n";
        let updated = upsert_top_level_bool(content, "onboarding", false);
        assert!(updated.contains("onboarding = false"));
        assert!(!updated.contains("onboarding = true"));
    }

    #[test]
    fn upsert_section_bool_adds_missing_section() {
        let updated = upsert_section_bool("", "ui.toast", "enabled", true);
        assert!(updated.contains("[ui.toast]"));
        assert!(updated.contains("enabled = true"));
    }

    #[test]
    fn remove_section_key_removes_matching_key_from_section() {
        let content =
            "[ui.toast]\nenabled = true\ndelivery = \"herdr\"\n[ui.sound]\nenabled = true\n";
        let updated = remove_section_key(content, "ui.toast", "enabled");
        assert!(!updated.contains("[ui.toast]\nenabled = true"));
        assert!(updated.contains("delivery = \"herdr\""));
        assert!(updated.contains("[ui.sound]\nenabled = true"));
    }

    #[test]
    fn config_diagnostic_summary_uses_compact_actionable_banner() {
        let diagnostics = vec![
            "one".to_string(),
            "two".to_string(),
            "three".to_string(),
            "four".to_string(),
            "five".to_string(),
        ];

        assert_eq!(
            config_diagnostic_summary(&diagnostics).as_deref(),
            Some("config.toml; herdr config check")
        );
    }

    #[test]
    fn config_diagnostic_summary_reports_unknown_keys_compactly() {
        let diagnostics = vec![
            "unknown config key ui.mouse_captur; ignoring key".to_string(),
            "unknown config key keys.new_tabb; ignoring key".to_string(),
        ];

        assert_eq!(
            config_diagnostic_summary(&diagnostics).as_deref(),
            Some("config.toml has unknown keys; herdr config check")
        );
    }

    #[test]
    fn config_diagnostic_summary_keeps_mixed_diagnostics_generic() {
        let diagnostics = vec![
            "invalid ui config: invalid type: string; keeping current ui settings".to_string(),
            "unknown config key keys.new_tabb; ignoring key".to_string(),
        ];

        assert_eq!(
            config_diagnostic_summary(&diagnostics).as_deref(),
            Some("config.toml; herdr config check")
        );
    }

    #[test]
    fn config_diagnostic_summary_reports_default_fallback() {
        let diagnostics = vec![
            "config parse error: TOML parse error at line 33, column 8\n   |\n33 | type = \"popup\"\n   |        ^^^^^^^\nunknown variant `popup`; using defaults"
                .to_string(),
        ];

        assert_eq!(
            config_diagnostic_summary(&diagnostics).as_deref(),
            Some("config.toml invalid; using defaults; herdr config check")
        );
    }

    #[test]
    fn config_diagnostic_summary_reports_unreadable_config_impact() {
        let startup = vec!["config read error: permission denied; using defaults".to_string()];
        assert_eq!(
            config_diagnostic_summary(&startup).as_deref(),
            Some("config.toml unreadable; using defaults; herdr config check")
        );

        let reload =
            vec!["config read error: permission denied; keeping current config".to_string()];
        assert_eq!(
            config_diagnostic_summary(&reload).as_deref(),
            Some("config.toml unreadable; keeping current config; herdr config check")
        );
    }

    #[test]
    fn config_diagnostic_summary_reports_retained_live_config() {
        let diagnostics = vec![
            "config parse error: TOML parse error at line 7, column 4; keeping current config"
                .to_string(),
        ];

        assert_eq!(
            config_diagnostic_summary(&diagnostics).as_deref(),
            Some("config.toml invalid; keeping current config; herdr config check")
        );
    }

    #[test]
    fn config_loaders_report_unreadable_path() {
        let _guard = crate::config::test_config_env_lock().lock().unwrap();
        let path =
            std::env::temp_dir().join(format!("herdr-config-unreadable-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        std::env::set_var(CONFIG_PATH_ENV_VAR, &path);

        let startup = Config::load();
        assert!(startup
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.contains("config read error")
                && diagnostic.contains("using defaults")));

        let reload = load_live_config().unwrap_err();
        assert!(reload.iter().any(|diagnostic| {
            diagnostic.contains("config read error")
                && diagnostic.contains("keeping current config")
        }));

        std::env::remove_var(CONFIG_PATH_ENV_VAR);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn load_live_config_parses_session_section() {
        let loaded = load_live_config_from_str(
            r#"
[session]
resume_agents_on_restore = true
"#,
        )
        .unwrap();

        assert!(loaded.config.session.resume_agents_on_restore);
        assert!(loaded.diagnostics.is_empty());
        assert!(loaded.invalid_sections.is_empty());
    }

    #[test]
    fn load_live_config_warns_about_unknown_theme_names() {
        let loaded = load_live_config_from_str(
            r#"
[theme]
name = "catppucin"
"#,
        )
        .unwrap();

        assert_eq!(loaded.diagnostics.len(), 1);
        assert!(loaded.diagnostics[0].contains("theme.name = \"catppucin\""));
    }

    #[test]
    fn load_live_config_parses_remote_ssh_config_files() {
        let loaded = load_live_config_from_str(
            r#"
[remote]
ssh_config_files = ["~/.config/my host/ssh_config", "/etc/extra_config"]
"#,
        )
        .unwrap();

        assert_eq!(
            loaded.config.remote.ssh_config_files,
            vec!["~/.config/my host/ssh_config", "/etc/extra_config"]
        );
        assert!(loaded.config.remote.manage_ssh_config);
        assert!(loaded.diagnostics.is_empty());
        assert!(loaded.invalid_sections.is_empty());

        let default = load_live_config_from_str("").unwrap();
        assert!(default.config.remote.ssh_config_files.is_empty());
    }

    /// Runs `check` with HERDR_CONFIG_PATH pointing at a config file with `content` (or at no file when None).
    fn with_config_file(content: Option<&str>, check: impl FnOnce()) {
        let _guard = crate::config::test_config_env_lock().lock().unwrap();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "herdr-config-log-retention-{}-{stamp}",
            std::process::id()
        ));
        let path = dir.join("config.toml");
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(content) = content {
            std::fs::write(&path, content).unwrap();
        }
        std::env::set_var(CONFIG_PATH_ENV_VAR, &path);
        check();
        std::env::remove_var(CONFIG_PATH_ENV_VAR);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The logger starts before `Config::load` runs, so it reads the setting from the file itself. Whatever is in the
    /// file, it must come out as a usable number of copies: the default 0 for anything it cannot use.
    #[test]
    fn startup_log_retained_files_reads_the_key_and_falls_back_to_none() {
        let cases: [(Option<&str>, usize); 8] = [
            (None, 0),
            (Some(""), 0),
            (Some("[session]\nlog_retained_files = 3\n"), 3),
            (Some("[session]\nlog_retained_files = 10\n"), 10),
            (Some("[session]\nlog_retained_files = 50\n"), 10),
            (Some("[session]\nlog_retained_files = \"many\"\n"), 0),
            (Some("[session\nlog_retained_files = 3\n"), 0),
            (Some("\u{feff}[session]\nlog_retained_files = 2\n"), 2),
        ];
        for (content, expected) in cases {
            with_config_file(content, || {
                assert_eq!(
                    startup_log_retained_files(),
                    expected,
                    "config file {content:?}"
                );
            });
        }
    }

    /// An unreadable config path (here a directory) is not an error for the logger: it logs with the default.
    #[test]
    fn startup_log_retained_files_is_zero_when_the_config_path_is_a_directory() {
        with_config_file(None, || {
            std::fs::create_dir_all(config_path()).unwrap();
            assert_eq!(startup_log_retained_files(), 0);
        });
    }

    /// A bad `log_retained_files` is reported for that key alone. Any other wrong type makes the startup load fall back
    /// to the defaults for EVERY setting (a parse error), including the program name herdr detects the Pi agent by.
    #[test]
    fn a_bad_log_retained_files_value_is_reported_without_resetting_other_settings() {
        let content = "[session]\nlog_retained_files = \"many\"\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n";
        with_config_file(Some(content), || {
            let startup = Config::load();
            assert_eq!(startup.config.agent.pi_program, "custom-pi");
            assert_eq!(startup.config.session.stop_timeout_ms, 5000);
            assert_eq!(startup.config.session.log_retained_files.files(), 0);
            assert_eq!(startup.diagnostics.len(), 1, "{:?}", startup.diagnostics);
            assert!(
                startup.diagnostics[0].starts_with(
                    "session.log_retained_files must be an integer between 0 and 10 (got string)"
                ),
                "{:?}",
                startup.diagnostics
            );

            let live = load_live_config().unwrap();
            assert_eq!(live.config.agent.pi_program, "custom-pi");
            assert_eq!(live.diagnostics, startup.diagnostics);
            assert!(live.invalid_sections.is_empty());
        });

        // A TOML date reaches the value type through the key capture `Config::load` runs for unknown-key reports, as a
        // one-key map. It must come out as a bad value of this key alone, not as a parse error for the whole file.
        let content = "[session]\nlog_retained_files = 1979-05-27\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n";
        with_config_file(Some(content), || {
            let startup = Config::load();
            assert_eq!(startup.config.agent.pi_program, "custom-pi");
            assert_eq!(startup.config.session.stop_timeout_ms, 5000);
            assert_eq!(startup.config.session.log_retained_files.files(), 0);
            assert_eq!(startup.diagnostics.len(), 1, "{:?}", startup.diagnostics);
            assert!(
                startup.diagnostics[0].starts_with(
                    "session.log_retained_files must be an integer between 0 and 10 (got "
                ),
                "{:?}",
                startup.diagnostics
            );
        });

        with_config_file(Some("[session]\nlog_retained_files = 3\n"), || {
            let startup = Config::load();
            assert_eq!(startup.config.session.log_retained_files.files(), 3);
            assert!(startup.diagnostics.is_empty(), "{:?}", startup.diagnostics);
        });
    }

    /// A wrong type for `close_pane_when_resumed_agent_exits` is reported for that key alone, at startup and on a reload.
    /// Any other wrong type makes the startup load fall back to the defaults for EVERY setting (a parse error).
    #[test]
    fn a_bad_close_pane_when_resumed_agent_exits_value_is_reported_without_resetting_other_settings(
    ) {
        for bad in ["\"yes\"", "1", "1979-05-27"] {
            let content = format!("[session]\nclose_pane_when_resumed_agent_exits = {bad}\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n");
            with_config_file(Some(&content), || {
                let startup = Config::load();
                assert_eq!(startup.config.agent.pi_program, "custom-pi", "{bad}");
                assert_eq!(startup.config.session.stop_timeout_ms, 5000, "{bad}");
                assert!(
                    !startup
                        .config
                        .session
                        .close_pane_when_resumed_agent_exits
                        .enabled(),
                    "{bad}"
                );
                assert_eq!(
                    startup.diagnostics.len(),
                    1,
                    "{bad}: {:?}",
                    startup.diagnostics
                );
                assert!(
                    startup.diagnostics[0].starts_with(
                        "session.close_pane_when_resumed_agent_exits must be true or false (got "
                    ),
                    "{bad}: {:?}",
                    startup.diagnostics
                );

                let live = load_live_config().unwrap();
                assert_eq!(live.config.agent.pi_program, "custom-pi", "{bad}");
                assert_eq!(live.config.session.stop_timeout_ms, 5000, "{bad}");
                // The startup load reads a TOML date through its key capture, as a string; the live load names it a datetime.
                // Both report the key and its wrong type, and neither resets anything.
                if bad != "1979-05-27" {
                    assert_eq!(live.diagnostics, startup.diagnostics, "{bad}");
                }
                assert_eq!(live.diagnostics.len(), 1, "{bad}: {:?}", live.diagnostics);
                assert!(
                    live.diagnostics[0].starts_with(
                        "session.close_pane_when_resumed_agent_exits must be true or false (got "
                    ),
                    "{bad}: {:?}",
                    live.diagnostics
                );
                assert!(live.invalid_sections.is_empty(), "{bad}");
            });
        }

        with_config_file(
            Some("[session]\nclose_pane_when_resumed_agent_exits = true\n"),
            || {
                let startup = Config::load();
                assert!(startup
                    .config
                    .session
                    .close_pane_when_resumed_agent_exits
                    .enabled());
                assert!(startup.diagnostics.is_empty(), "{:?}", startup.diagnostics);
                let live = load_live_config().unwrap();
                assert!(live
                    .config
                    .session
                    .close_pane_when_resumed_agent_exits
                    .enabled());
                assert!(live.diagnostics.is_empty(), "{:?}", live.diagnostics);
            },
        );
    }

    /// A wrong type for `skip_ended_agent_panes_on_restore` is reported for that key alone, at startup and on a reload.
    /// Any other wrong type makes the startup load fall back to the defaults for EVERY setting (a parse error).
    #[test]
    fn a_bad_skip_ended_agent_panes_on_restore_value_is_reported_without_resetting_other_settings()
    {
        for bad in ["\"yes\"", "1", "1979-05-27"] {
            let content = format!("[session]\nskip_ended_agent_panes_on_restore = {bad}\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n");
            with_config_file(Some(&content), || {
                let startup = Config::load();
                assert_eq!(startup.config.agent.pi_program, "custom-pi", "{bad}");
                assert_eq!(startup.config.session.stop_timeout_ms, 5000, "{bad}");
                assert!(
                    !startup
                        .config
                        .session
                        .skip_ended_agent_panes_on_restore
                        .enabled(),
                    "{bad}"
                );
                assert_eq!(
                    startup.diagnostics.len(),
                    1,
                    "{bad}: {:?}",
                    startup.diagnostics
                );
                assert!(
                    startup.diagnostics[0].starts_with(
                        "session.skip_ended_agent_panes_on_restore must be true or false (got "
                    ),
                    "{bad}: {:?}",
                    startup.diagnostics
                );

                let live = load_live_config().unwrap();
                assert_eq!(live.config.agent.pi_program, "custom-pi", "{bad}");
                assert_eq!(live.config.session.stop_timeout_ms, 5000, "{bad}");
                // The startup load reads a TOML date through its key capture, as a string; the live load names it a datetime.
                // Both report the key and its wrong type, and neither resets anything.
                if bad != "1979-05-27" {
                    assert_eq!(live.diagnostics, startup.diagnostics, "{bad}");
                }
                assert_eq!(live.diagnostics.len(), 1, "{bad}: {:?}", live.diagnostics);
                assert!(
                    live.diagnostics[0].starts_with(
                        "session.skip_ended_agent_panes_on_restore must be true or false (got "
                    ),
                    "{bad}: {:?}",
                    live.diagnostics
                );
                assert!(live.invalid_sections.is_empty(), "{bad}");
            });
        }

        with_config_file(
            Some("[session]\nskip_ended_agent_panes_on_restore = true\n"),
            || {
                let startup = Config::load();
                assert!(startup
                    .config
                    .session
                    .skip_ended_agent_panes_on_restore
                    .enabled());
                assert!(startup.diagnostics.is_empty(), "{:?}", startup.diagnostics);
                let live = load_live_config().unwrap();
                assert!(live
                    .config
                    .session
                    .skip_ended_agent_panes_on_restore
                    .enabled());
                assert!(live.diagnostics.is_empty(), "{:?}", live.diagnostics);
            },
        );
    }

    /// A wrong value for `restore_pane_launch_env` is reported for that key alone, at startup and on a reload, and the list stays
    /// empty. Any other wrong type would make the startup load fall back to the defaults for EVERY setting (a parse error).
    #[test]
    fn a_bad_restore_pane_launch_env_value_is_reported_without_resetting_other_settings() {
        for bad in [
            "\"ZDOTDIR\"",
            "1",
            "[\"ZDOTDIR\", 1]",
            "[\"A=B\"]",
            "[\"\"]",
        ] {
            let content = format!("[session]\nrestore_pane_launch_env = {bad}\nstop_timeout_ms = 5000\n[agent]\npi_program = \"custom-pi\"\n");
            with_config_file(Some(&content), || {
                let startup = Config::load();
                assert_eq!(startup.config.agent.pi_program, "custom-pi", "{bad}");
                assert_eq!(startup.config.session.stop_timeout_ms, 5000, "{bad}");
                assert!(
                    startup
                        .config
                        .session
                        .restore_pane_launch_env
                        .names()
                        .is_empty(),
                    "{bad}"
                );
                assert_eq!(
                    startup.diagnostics.len(),
                    1,
                    "{bad}: {:?}",
                    startup.diagnostics
                );
                assert!(
                    startup.diagnostics[0].starts_with("session.restore_pane_launch_env "),
                    "{bad}: {:?}",
                    startup.diagnostics
                );

                let live = load_live_config().unwrap();
                assert_eq!(live.config.agent.pi_program, "custom-pi", "{bad}");
                assert_eq!(live.config.session.stop_timeout_ms, 5000, "{bad}");
                assert!(
                    live.config
                        .session
                        .restore_pane_launch_env
                        .names()
                        .is_empty(),
                    "{bad}"
                );
                assert_eq!(live.diagnostics, startup.diagnostics, "{bad}");
                assert!(live.invalid_sections.is_empty(), "{bad}");
            });
        }

        with_config_file(
            Some("[session]\nrestore_pane_launch_env = [\"ZDOTDIR\", \"LANG\"]\n"),
            || {
                let startup = Config::load();
                assert_eq!(
                    startup.config.session.restore_pane_launch_env.names(),
                    ["ZDOTDIR", "LANG"]
                );
                assert!(startup.diagnostics.is_empty(), "{:?}", startup.diagnostics);
                let live = load_live_config().unwrap();
                assert_eq!(
                    live.config.session.restore_pane_launch_env.names(),
                    ["ZDOTDIR", "LANG"]
                );
                assert!(live.diagnostics.is_empty(), "{:?}", live.diagnostics);
            },
        );
    }

    #[test]
    fn load_live_config_parses_agent_section() {
        let loaded = load_live_config_from_str(
            r#"
[agent]
pi_program = "custom-pi"
"#,
        )
        .unwrap();

        assert_eq!(loaded.config.agent.pi_program, "custom-pi");
        assert!(loaded.diagnostics.is_empty());
        assert!(loaded.invalid_sections.is_empty());
    }

    #[test]
    fn startup_and_live_agent_config_default_blank_pi_program_to_pi() {
        let _guard = crate::config::test_config_env_lock().lock().unwrap();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "herdr-config-blank-pi-program-{}-{stamp}",
            std::process::id()
        ));
        let path = dir.join("config.toml");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "[agent]\npi_program = \"   \"\n").unwrap();
        std::env::set_var(CONFIG_PATH_ENV_VAR, &path);

        let startup = Config::load();
        assert_eq!(startup.config.agent.pi_program, "pi");
        assert!(startup.diagnostics.is_empty());

        let live = load_live_config().unwrap();
        assert_eq!(live.config.agent.pi_program, "pi");
        assert!(live.diagnostics.is_empty());
        assert!(live.invalid_sections.is_empty());

        std::env::remove_var(CONFIG_PATH_ENV_VAR);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn load_live_config_warns_about_unknown_top_level_sections() {
        let loaded = load_live_config_from_str(
            r#"
[toast]
delivery = "system"

[ui.toast]
delivery = "herdr"
"#,
        )
        .unwrap();

        assert_eq!(
            loaded.diagnostics,
            vec!["unknown config section [toast]; did you mean [ui.toast]? ignoring section"]
        );
        assert!(loaded.invalid_sections.is_empty());
        assert_eq!(
            loaded.config.ui.toast.delivery,
            super::super::ToastDelivery::Herdr
        );
    }

    #[test]
    fn load_live_config_warns_about_unknown_keys_and_applies_known_siblings() {
        let loaded = load_live_config_from_str(
            r##"
plugin = []

[theme.custom]
accentt = "#ffffff"

[advanced]
scrollback_lines = 42

[keys]
fullscreen = "prefix+z"
new_tabb = "prefix+t"

[[keys.command]]
key = "prefix+g"
command = "git status"
descrption = "status"

[ui]
mouse_capture = false
mouse_captur = true
"foo.bar" = true
"foo.?.bar" = false

[ui.toast]
enabled = true
delivry = "system"

[ui.sidebar.agents.rows_by_agent]
claude = [["terminal_title"]]
"##,
        )
        .unwrap();

        assert_eq!(
            loaded.diagnostics,
            vec![
                "unknown config key plugin; ignoring key",
                "unknown config key theme.custom.accentt; ignoring key",
                "unknown config key keys.command.0.descrption; ignoring key",
                "unknown config key keys.new_tabb; ignoring key",
                "unknown config key ui.\"foo.?.bar\"; ignoring key",
                "unknown config key ui.\"foo.bar\"; ignoring key",
                "unknown config key ui.mouse_captur; ignoring key",
                "unknown config key ui.toast.delivry; ignoring key",
            ]
        );
        assert!(loaded.invalid_sections.is_empty());
        assert_eq!(loaded.config.advanced.scrollback_limit_bytes, 42);
        assert!(!loaded.config.ui.mouse_capture);
        assert_eq!(
            loaded.config.ui.toast.delivery,
            super::super::ToastDelivery::Herdr
        );
        assert!(loaded
            .config
            .keybinds()
            .zoom
            .bindings
            .iter()
            .any(|binding| binding.label == "prefix+z"));
    }

    #[test]
    fn load_live_config_applies_agent_panel_scope_and_modes_without_warning() {
        let loaded = load_live_config_from_str(
            r#"
[ui]
agent_panel_scope = "current"
agent_panel_modes = ["priority", "space"]
agent_panel_sort = "priority"
"#,
        )
        .unwrap();

        assert!(loaded.diagnostics.is_empty());
        assert!(loaded.invalid_sections.is_empty());
        assert_eq!(
            loaded.config.ui.agent_panel_sort,
            super::super::AgentPanelSortConfig::Priority
        );
        assert_eq!(
            loaded.config.ui.agent_panel_scope,
            super::super::AgentPanelScopeConfig::Current
        );
        assert_eq!(
            loaded.config.ui.agent_panel_modes,
            [
                super::super::AgentPanelModeConfig::Priority,
                super::super::AgentPanelModeConfig::Space,
            ]
        );
    }

    #[test]
    fn load_live_config_discards_ignored_keys_from_an_invalid_section() {
        let loaded = load_live_config_from_str(
            r#"
[ui]
mouse_capture = "yes"
mouse_captur = true
"#,
        )
        .unwrap();

        assert_eq!(loaded.diagnostics.len(), 1);
        assert!(loaded.diagnostics[0].contains("invalid ui config"));
        assert!(!loaded.diagnostics[0].starts_with("unknown config key"));
        assert_eq!(loaded.invalid_sections, vec!["ui"]);
    }

    #[test]
    fn startup_config_applies_owner_agent_panel_lines_without_warning() {
        let _guard = crate::config::test_config_env_lock().lock().unwrap();
        let path = std::env::temp_dir().join(format!(
            "herdr-config-agent-panel-{}.toml",
            std::process::id()
        ));
        std::fs::write(
            &path,
            "[ui]\nagent_panel_scope = \"current\"\nagent_panel_modes = [\"priority\", \"space\"]\n",
        )
        .unwrap();
        std::env::set_var(CONFIG_PATH_ENV_VAR, &path);

        let loaded = Config::load();

        std::env::remove_var(CONFIG_PATH_ENV_VAR);
        let _ = std::fs::remove_file(path);

        assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
        assert_eq!(
            loaded.config.ui.agent_panel_scope,
            super::super::AgentPanelScopeConfig::Current
        );
        assert_eq!(
            loaded.config.ui.agent_panel_modes,
            [
                super::super::AgentPanelModeConfig::Priority,
                super::super::AgentPanelModeConfig::Space,
            ]
        );
    }

    #[test]
    fn startup_config_load_warns_about_unknown_top_level_sections() {
        let _guard = crate::config::test_config_env_lock().lock().unwrap();
        let path = std::env::temp_dir().join(format!(
            "herdr-config-unknown-section-{}.toml",
            std::process::id()
        ));
        std::fs::write(
            &path,
            r#"
[[plugin]]
id = "example"

[ui.toast]
delivery = "system"
"#,
        )
        .unwrap();
        std::env::set_var(CONFIG_PATH_ENV_VAR, &path);

        let loaded = Config::load();

        assert_eq!(
            loaded.diagnostics,
            vec!["unknown config section [[plugin]]; ignoring section"]
        );
        assert_eq!(
            loaded.config.ui.toast.delivery,
            super::super::ToastDelivery::System
        );

        std::env::remove_var(CONFIG_PATH_ENV_VAR);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn remove_keybinding_config_sections_removes_keys_tables_only() {
        let content = r#"onboarding = false

[theme]
name = "catppuccin"

[keys]
prefix = "ctrl+a"
new_tab = "c"

[[keys.command]]
key = "g"
command = "lazygit"

[keys.indexed]
tabs = "ctrl"

[ui]
mouse_capture = false
"#;

        let (updated, removed) = remove_keybinding_config_sections(content);

        assert!(removed);
        assert!(updated.contains("onboarding = false"));
        assert!(updated.contains("[theme]\nname = \"catppuccin\""));
        assert!(updated.contains("[ui]\nmouse_capture = false"));
        assert!(!updated.contains("[keys]"));
        assert!(!updated.contains("[[keys.command]]"));
        assert!(!updated.contains("[keys.indexed]"));
        assert!(toml::from_str::<toml::Value>(&updated).is_ok());
    }

    #[test]
    fn remove_keybinding_config_sections_reports_noop_without_keys() {
        let content = "[ui]\nmouse_capture = true\n";
        let (updated, removed) = remove_keybinding_config_sections(content);
        assert!(!removed);
        assert_eq!(updated, content);
    }

    #[test]
    fn normalize_utf8_bom_removes_a_leading_bom() {
        let content = "\u{feff}onboarding = false\n[terminal]\n";
        assert_eq!(
            normalize_utf8_bom(content),
            "onboarding = false\n[terminal]\n"
        );
    }

    #[test]
    fn normalize_utf8_bom_recovers_from_a_displaced_mid_file_bom() {
        let content = "onboarding = false\n\u{feff}[terminal]\ndefault_shell = \"pwsh.exe\"\n";
        let normalized = normalize_utf8_bom(content);
        assert_eq!(
            normalized,
            "onboarding = false\n[terminal]\ndefault_shell = \"pwsh.exe\"\n"
        );
        assert!(normalized.parse::<toml::Value>().is_ok());
    }

    #[test]
    fn normalize_utf8_bom_preserves_boms_in_multiline_basic_strings() {
        let content = "[theme]\nname = \"\"\"\nfirst\n\u{feff}second\n\"\"\"\n";
        assert!(content.parse::<toml::Value>().is_ok());
        assert_eq!(normalize_utf8_bom(content), content);
    }

    #[test]
    fn normalize_utf8_bom_preserves_boms_in_multiline_literal_strings() {
        let content = "[theme]\nname = '''\nfirst\n\u{feff}second\n'''\n";
        assert!(content.parse::<toml::Value>().is_ok());
        assert_eq!(normalize_utf8_bom(content), content);
    }

    #[test]
    fn normalize_utf8_bom_preserves_string_boms_despite_other_errors() {
        let content = "[theme]\nname = \"\"\"\nfirst\n\u{feff}second\n\"\"\"\nbroken = \n";
        assert!(content.parse::<toml::Value>().is_err());
        assert_eq!(normalize_utf8_bom(content), content);
    }

    #[test]
    fn config_load_recovers_from_a_mid_file_bom() {
        let _guard = crate::config::test_config_env_lock().lock().unwrap();
        let path = std::env::temp_dir().join(format!(
            "herdr-config-mid-file-bom-{}.toml",
            std::process::id()
        ));
        std::fs::write(
            &path,
            b"onboarding = false\n\xEF\xBB\xBF[terminal]\ndefault_shell = \"pwsh.exe\"\n",
        )
        .unwrap();
        std::env::set_var(CONFIG_PATH_ENV_VAR, &path);

        let loaded = Config::load();

        std::env::remove_var(CONFIG_PATH_ENV_VAR);
        let _ = std::fs::remove_file(path);

        assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
        assert_eq!(loaded.config.terminal.default_shell, "pwsh.exe");
    }
}

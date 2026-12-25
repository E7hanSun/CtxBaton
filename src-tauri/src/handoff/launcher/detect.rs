//! Local AI IDE / CLI binary detection and direct desktop app focus helpers.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::handoff::settings::AppSettings;
use crate::ucf::SourceTool;

use super::{antigravity, claude, codex};

#[cfg(target_os = "macos")]
const BUNDLED_CODEX_CANDIDATES: &[&str] = &[
    "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
    "/Applications/Codex.app/Contents/Resources/codex",
    "/Applications/Codex.app/Contents/MacOS/codex",
];

/// Prefer an intact absolute Codex binary over a potentially broken PATH shim.
pub fn resolve_codex_binary() -> String {
    #[cfg(target_os = "macos")]
    {
        for candidate in BUNDLED_CODEX_CANDIDATES {
            if Path::new(candidate).is_file() {
                return (*candidate).to_string();
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(&appdata).join("npm").join("codex.cmd"));
            candidates.push(PathBuf::from(&appdata).join("npm").join("codex.exe"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(PathBuf::from(&local).join("Programs").join("Codex").join("codex.exe"));
            candidates.push(
                PathBuf::from(&local)
                    .join("Programs")
                    .join("OpenAI Codex")
                    .join("resources")
                    .join("codex.exe"),
            );
        }
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("codex.exe"));
        }
        for p in candidates {
            if p.is_file() {
                return p.to_string_lossy().to_string();
            }
        }
    }
    "codex".to_string()
}

/// Resolve `claude` binary across common install locations so packaged apps work
/// even when GUI apps do not inherit shell PATH.
pub fn resolve_claude_binary() -> String {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("claude.exe"));
            candidates.push(home.join(".claude").join("local").join("claude.exe"));
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(&appdata).join("npm").join("claude.cmd"));
            candidates.push(PathBuf::from(&appdata).join("npm").join("claude.exe"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(&local)
                    .join("Programs")
                    .join("claude-code")
                    .join("claude.exe"),
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("claude"));
            candidates.push(home.join(".claude").join("local").join("claude"));
        }
        candidates.push(PathBuf::from("/opt/homebrew/bin/claude"));
        candidates.push(PathBuf::from("/usr/local/bin/claude"));
    }

    for p in candidates {
        if p.is_file() {
            return p.to_string_lossy().to_string();
        }
    }
    "claude".to_string()
}

/// Resolve official `agy` (Antigravity CLI) binary if installed.
pub fn resolve_agy_binary() -> Option<String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("agy.exe"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(&local)
                    .join("Programs")
                    .join("Antigravity")
                    .join("agy.exe"),
            );
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(&appdata).join("npm").join("agy.cmd"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("agy"));
        }
        candidates.push(PathBuf::from("/opt/homebrew/bin/agy"));
        candidates.push(PathBuf::from("/usr/local/bin/agy"));
    }

    for p in candidates {
        if p.is_file() {
            return Some(p.to_string_lossy().to_string());
        }
    }
    None
}

pub fn has_codex_desktop_app() -> bool {
    #[cfg(target_os = "macos")]
    {
        Path::new("/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex").is_file()
            || Path::new("/Applications/Codex.app").is_dir()
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs");
            return base.join("Codex").join("Codex.exe").is_file()
                || base.join("OpenAI Codex").join("Codex.exe").is_file();
        }
        false
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

pub fn has_claude_desktop_app() -> bool {
    detect_claude_desktop_path().is_some()
}

pub fn detect_codex_desktop_path() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        for p in [
            "/Applications/Codex.app",
            "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
        ] {
            if Path::new(p).exists() {
                return Some(p.to_string());
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs");
            for p in [
                base.join("Codex").join("Codex.exe"),
                base.join("OpenAI Codex").join("Codex.exe"),
            ] {
                if p.is_file() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

pub fn detect_claude_desktop_path() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Claude.app").is_dir() {
            return Some("/Applications/Claude.app".to_string());
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let root = PathBuf::from(local);
            for p in [
                root.join("AnthropicClaude").join("Claude.exe"),
                root.join("Programs").join("Claude").join("Claude.exe"),
            ] {
                if p.is_file() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

pub fn detect_antigravity_desktop_path() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        for p in [
            "/Applications/Antigravity.app",
            "/Applications/Antigravity IDE.app",
        ] {
            if Path::new(p).is_dir() {
                return Some(p.to_string());
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let exe = PathBuf::from(local)
                .join("Programs")
                .join("Antigravity")
                .join("Antigravity.exe");
            if exe.is_file() {
                return Some(exe.to_string_lossy().to_string());
            }
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

fn find_in_path(binary_name: &str) -> Option<String> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
        #[cfg(target_os = "windows")]
        {
            for ext in ["exe", "cmd", "bat"] {
                let win_candidate = dir.join(format!("{binary_name}.{ext}"));
                if win_candidate.is_file() {
                    return Some(win_candidate.to_string_lossy().to_string());
                }
            }
        }
    }
    None
}

fn detect_cli_binary(tool: SourceTool) -> Option<String> {
    match tool {
        SourceTool::ClaudeCode => {
            let resolved = resolve_claude_binary();
            if Path::new(&resolved).is_file() {
                Some(resolved)
            } else {
                find_in_path("claude")
            }
        }
        SourceTool::Codex => {
            let resolved = resolve_codex_binary();
            if Path::new(&resolved).is_file() {
                Some(resolved)
            } else {
                find_in_path("codex")
            }
        }
        SourceTool::Antigravity => resolve_agy_binary().or_else(|| find_in_path("agy")),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedIde {
    pub tool: SourceTool,
    pub display_name: String,
    pub detected: bool,
    pub enabled: bool,
    pub desktop_app_installed: bool,
    pub desktop_app_path: Option<String>,
    pub cli_installed: bool,
    pub cli_path: Option<String>,
    pub data_dir_exists: bool,
    pub data_dir_path: Option<String>,
    pub session_count: usize,
}

/// Auto-detect which supported AI IDEs / CLIs are installed on this machine
/// and combine with user enable/disable overrides.
pub fn detect_installed_ides(
    counts: (usize, usize, usize),
    settings: &AppSettings,
) -> Vec<DetectedIde> {
    let home = dirs::home_dir();
    let (cc_count, codex_count, agy_count) = counts;

    let specs: [(SourceTool, Option<String>, Option<PathBuf>, usize); 3] = [
        (
            SourceTool::Antigravity,
            detect_antigravity_desktop_path(),
            home.as_ref().map(|h| h.join(".gemini").join("antigravity")),
            agy_count,
        ),
        (
            SourceTool::Codex,
            detect_codex_desktop_path(),
            home.as_ref().map(|h| h.join(".codex")),
            codex_count,
        ),
        (
            SourceTool::ClaudeCode,
            detect_claude_desktop_path(),
            home.as_ref().map(|h| h.join(".claude")),
            cc_count,
        ),
    ];

    let mut out = Vec::with_capacity(3);
    for (tool, desktop_path, data_dir, session_count) in specs {
        let cli_path = detect_cli_binary(tool);
        let data_dir_exists = data_dir.as_ref().map(|p| p.exists()).unwrap_or(false);
        let desktop_app_installed = desktop_path.is_some();
        let cli_installed = cli_path.is_some();
        let detected =
            desktop_app_installed || cli_installed || (data_dir_exists && session_count > 0);
        let enabled = settings
            .tool_overrides
            .get(tool.as_str())
            .copied()
            .unwrap_or(detected);

        out.push(DetectedIde {
            tool,
            display_name: tool.display_name().to_string(),
            detected,
            enabled,
            desktop_app_installed,
            desktop_app_path: desktop_path,
            cli_installed,
            cli_path,
            data_dir_exists,
            data_dir_path: data_dir.map(|p| p.to_string_lossy().to_string()),
            session_count,
        });
    }

    out.sort_by_key(|item| (!item.detected, !item.enabled));
    out
}

/// Launch or focus a supported IDE desktop app directly from Settings.
pub fn open_ide_app(tool: SourceTool) -> Result<(), String> {
    match tool {
        SourceTool::Antigravity => antigravity::open_antigravity_app(None),
        SourceTool::ClaudeCode => claude::open_claude_desktop_app(),
        SourceTool::Codex => codex::open_codex_desktop_app(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_installed_ides_respects_user_overrides() {
        let mut settings = AppSettings::default();
        settings.tool_overrides.insert("codex".to_string(), false);
        settings
            .tool_overrides
            .insert("claude_code".to_string(), true);

        let detected = detect_installed_ides((5, 12, 3), &settings);
        assert_eq!(detected.len(), 3);

        let codex = detected.iter().find(|d| d.tool == SourceTool::Codex).unwrap();
        assert!(!codex.enabled);
        assert_eq!(codex.session_count, 12);

        let claude = detected
            .iter()
            .find(|d| d.tool == SourceTool::ClaudeCode)
            .unwrap();
        assert!(claude.enabled);
        assert_eq!(claude.session_count, 5);
    }
}

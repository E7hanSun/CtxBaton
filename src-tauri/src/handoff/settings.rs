//! Local user settings persistence (`~/Library/Application Support/CtxBaton/settings.json`).
//! Strictly local-first; never uploaded or committed.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LlmProvider {
    #[default]
    None,
    OpenaiCompatible,
    Anthropic,
    Gemini,
    Ollama,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmSettings {
    #[serde(default)]
    pub provider: LlmProvider,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub model: String,
}

impl Default for LlmSettings {
    fn default() -> Self {
        Self {
            provider: LlmProvider::None,
            base_url: String::new(),
            api_key: String::new(),
            model: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TerminalPreference {
    #[default]
    Auto,
    Terminal,
    Iterm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClaudeLaunchMode {
    #[default]
    Auto,
    DesktopApp,
    TerminalCli,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CodexLaunchMode {
    #[default]
    Auto,
    DesktopApp,
    TerminalCli,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AntigravityLaunchMode {
    #[default]
    DesktopApp,
    TerminalCli,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LauncherSettings {
    #[serde(default)]
    pub terminal: TerminalPreference,
    #[serde(default)]
    pub claude_launch_mode: ClaudeLaunchMode,
    #[serde(default)]
    pub codex_launch_mode: CodexLaunchMode,
    #[serde(default)]
    pub antigravity_launch_mode: AntigravityLaunchMode,
    #[serde(default)]
    pub antigravity_ls_address: String,
    #[serde(default)]
    pub antigravity_csrf_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppSettings {
    #[serde(default)]
    pub llm: LlmSettings,
    #[serde(default)]
    pub launcher: LauncherSettings,
    /// Optional per-tool enable overrides (`"claude_code" | "codex" | "antigravity"` -> bool).
    /// When absent for a tool, CtxBaton defaults to enabling it automatically if detected locally.
    #[serde(default)]
    pub tool_overrides: BTreeMap<String, bool>,
}

impl AppSettings {
    pub fn settings_path() -> PathBuf {
        let base = dirs::data_local_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("CtxBaton").join("settings.json")
    }

    pub fn load() -> Self {
        let path = Self::settings_path();
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(parsed) = serde_json::from_str::<Self>(&raw)
        {
            return parsed;
        }
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::settings_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create settings dir failed: {e}"))?;
        }
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| format!("serialize settings failed: {e}"))?;
        std::fs::write(&path, body).map_err(|e| format!("write settings failed: {e}"))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }

        Ok(())
    }
}

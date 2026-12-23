//! Universal Context Format (UCF) core data structures.
//! All IDE adapters map bidirectionally to UCF to avoid N x N coupling.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceTool {
    ClaudeCode,
    Codex,
    Antigravity,
}

impl SourceTool {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude_code" => Some(Self::ClaudeCode),
            "codex" => Some(Self::Codex),
            "antigravity" => Some(Self::Antigravity),
            _ => None,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "OpenAI Codex",
            Self::Antigravity => "Google Antigravity",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub native_id: String,
    pub source_tool: SourceTool,
    pub workspace_path: Option<String>,
    pub git_branch: Option<String>,
    pub title: String,
    pub preview: String,
    pub model: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub token_estimate: u64,
    pub message_count: u32,
    pub parent_session_id: Option<String>,
    pub is_archived: bool,
    pub source_path: String,
    pub source_mtime_ms: i64,
    pub source_size_bytes: u64,
}

impl Session {
    pub fn make_id(tool: SourceTool, native_id: &str) -> String {
        format!("{}:{}", tool.as_str(), native_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "name")]
pub enum ToolKind {
    ReadFile,
    EditFile,
    RunCommand,
    Search,
    Browser,
    McpCall,
    Other(String),
}

impl ToolKind {
    pub fn classify(tool_name: &str) -> Self {
        let lower = tool_name.to_ascii_lowercase();
        match lower.as_str() {
            "read" | "read_file" | "view_file" | "view_file_outline" | "view_code_item" => {
                Self::ReadFile
            }
            "edit" | "write" | "edit_file" | "write_file" | "replace_file_content"
            | "multi_replace_file_content" | "apply_patch" => Self::EditFile,
            "bash" | "exec" | "exec_command" | "shell_command" | "run_command" | "shell"
            | "terminal" => Self::RunCommand,
            "grep" | "glob" | "search_web" | "grep_search" | "find_by_name" | "web_search"
            | "webfetch" => Self::Search,
            "webview_browser" | "browser" => Self::Browser,
            name if name == "call_mcp_tool" || name.starts_with("mcp__") => Self::McpCall,
            _ => Self::Other(tool_name.to_string()),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::ReadFile => "read_file".to_string(),
            Self::EditFile => "edit_file".to_string(),
            Self::RunCommand => "run_command".to_string(),
            Self::Search => "search".to_string(),
            Self::Browser => "browser".to_string(),
            Self::McpCall => "mcp_call".to_string(),
            Self::Other(name) => name.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventRole {
    User,
    Assistant,
    Tool,
    System,
    Artifact,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub seq: u32,
    pub role: EventRole,
    pub timestamp: Option<i64>,
    pub content: String,
    pub tool_kind: Option<ToolKind>,
    pub tool_name: Option<String>,
    pub tool_input: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRef {
    pub name: String,
    pub path: String,
    pub summary: Option<String>,
    pub updated_at: Option<String>,
    pub user_facing: bool,
    pub content_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoSnapshot {
    pub workspace_path: String,
    pub git_branch: Option<String>,
    pub git_status: String,
    pub git_diff_stat: String,
    pub modified_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionDetail {
    pub session: Session,
    pub events: Vec<Event>,
    pub artifacts: Vec<ArtifactRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub session: Session,
    pub snippet: String,
    pub rank: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncSummary {
    pub total_sessions: usize,
    /// Rows written this pass, for any reason.
    pub indexed_sessions: usize,
    pub skipped_unchanged: usize,
    /// Indexed sessions that no longer exist at the source and were removed.
    #[serde(default)]
    pub removed_sessions: usize,
    /// Part of `indexed_sessions`: unchanged sessions whose full text was filled in now.
    #[serde(default)]
    pub backfilled_sessions: usize,
    /// Sessions still indexed by title and preview only, waiting for a later pass.
    #[serde(default)]
    pub pending_deep_index: usize,
    pub claude_code_count: usize,
    pub codex_count: usize,
    pub antigravity_count: usize,
    pub duration_ms: u64,
    pub warnings: Vec<String>,
}

impl SyncSummary {
    /// Whether session lists could look different after this pass. Filling in full text for
    /// unchanged sessions does not count: it only affects search results.
    pub fn has_visible_changes(&self) -> bool {
        self.indexed_sessions > self.backfilled_sessions || self.removed_sessions > 0
    }
}

/// Truncate UTF-8 text safely by byte budget while preserving valid char boundaries.
pub fn truncate_utf8(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = input[..end].to_string();
    out.push_str("\n…[truncated]");
    out
}

/// Clean single-line preview snippet from raw text.
pub fn make_preview(input: &str, max_chars: usize) -> String {
    let compact: String = input
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = compact.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

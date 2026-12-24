export type SourceTool = "claude_code" | "codex" | "antigravity";

export interface Session {
  id: string;
  native_id: string;
  source_tool: SourceTool;
  workspace_path: string | null;
  git_branch: string | null;
  title: string;
  preview: string;
  model: string | null;
  created_at: number;
  updated_at: number;
  token_estimate: number;
  message_count: number;
  parent_session_id: string | null;
  is_archived: boolean;
  source_path: string;
  source_mtime_ms: number;
  source_size_bytes: number;
}

export type EventRole = "user" | "assistant" | "tool" | "system" | "artifact";

export type ToolKind =
  | { kind: "read_file" }
  | { kind: "edit_file" }
  | { kind: "run_command" }
  | { kind: "search" }
  | { kind: "browser" }
  | { kind: "mcp_call" }
  | { kind: "other"; name: string };

export interface Event {
  seq: number;
  role: EventRole;
  timestamp: number | null;
  content: string;
  tool_kind: ToolKind | null;
  tool_name: string | null;
  tool_input: string | null;
  is_error: boolean;
}

export interface ArtifactRef {
  name: string;
  path: string;
  summary: string | null;
  updated_at: string | null;
  user_facing: boolean;
  content_preview: string | null;
}

export interface SessionDetail {
  session: Session;
  events: Event[];
  artifacts: ArtifactRef[];
}

export interface SearchHit {
  session: Session;
  snippet: string;
  rank: number;
}

export interface WorkspaceSummary {
  workspace_path: string;
  session_count: number;
  latest_updated_at: number;
  tools: SourceTool[];
}

export interface SyncSummary {
  total_sessions: number;
  indexed_sessions: number;
  skipped_unchanged: number;
  removed_sessions: number;
  backfilled_sessions: number;
  pending_deep_index: number;
  claude_code_count: number;
  codex_count: number;
  antigravity_count: number;
  duration_ms: number;
  warnings: string[];
}

export type HandoffTarget =
  | "claude_code"
  | "codex"
  | "antigravity"
  | "generic";

export interface HandoffOptions {
  target: HandoffTarget;
  include_git_snapshot: boolean;
  include_artifacts: boolean;
  max_recent_turns: number;
  custom_next_step: string | null;
  use_llm?: boolean;
}

export interface RepoSnapshot {
  workspace_path: string;
  git_branch: string | null;
  git_status: string;
  git_diff_stat: string;
  modified_files: string[];
}

export interface HandoffPackage {
  markdown: string;
  estimated_tokens: number;
  compression_mode: string;
  suggested_file_path: string | null;
  cli_launch_command: string | null;
  repo_snapshot: RepoSnapshot | null;
  redacted_secrets: number;
}

export type LlmProvider =
  | "none"
  | "openai_compatible"
  | "anthropic"
  | "gemini"
  | "ollama";

export type TerminalPreference = "auto" | "terminal" | "iterm";
export type ClaudeLaunchMode = "auto" | "desktop_app" | "terminal_cli";
export type CodexLaunchMode = "auto" | "desktop_app" | "terminal_cli";
export type AntigravityLaunchMode = "desktop_app" | "terminal_cli";

export interface AppSettings {
  llm: {
    provider: LlmProvider;
    base_url: string;
    api_key: string;
    model: string;
  };
  launcher: {
    terminal: TerminalPreference;
    claude_launch_mode: ClaudeLaunchMode;
    codex_launch_mode: CodexLaunchMode;
    antigravity_launch_mode: AntigravityLaunchMode;
    antigravity_ls_address: string;
    antigravity_csrf_token: string;
  };
  tool_overrides: Record<string, boolean>;
}

export interface DetectedIde {
  tool: SourceTool;
  display_name: string;
  detected: boolean;
  enabled: boolean;
  desktop_app_installed: boolean;
  desktop_app_path: string | null;
  cli_installed: boolean;
  cli_path: string | null;
  data_dir_exists: boolean;
  data_dir_path: string | null;
  session_count: number;
}

export interface LaunchResult {
  launched: boolean;
  method: string;
  message: string;
  handoff_file: string | null;
  conversation_id: string | null;
}

export type RawTarget = "claude_code" | "codex";

export interface RawTransferResult {
  target: RawTarget;
  new_session_id: string;
  written_path: string;
  resume_command: string;
  transferred_messages: number;
  launched: boolean;
  warnings: string[];
  redacted_secrets: number;
}

export interface RuleFileState {
  name: string;
  path: string;
  exists: boolean;
  size_bytes: number;
  content: string;
}

export interface McpServerEntry {
  name: string;
  transport: string;
  command: string | null;
  args: string[];
  url: string | null;
  env_keys: string[];
  sources: string[];
}

export interface ConfigHubSnapshot {
  workspace_path: string;
  rules: RuleFileState[];
  rules_in_sync: boolean;
  mcp_servers: McpServerEntry[];
}

export interface ConfigSyncResult {
  written_paths: string[];
  backups: string[];
  message: string;
}

export interface UpdateInfo {
  current_version: string;
  available: boolean;
  version: string | null;
  date: string | null;
  body: string | null;
}

export interface UpdateProgressEvent {
  stage: "downloading" | "installing" | "restarting" | string;
  downloaded_bytes: number;
  total_bytes: number | null;
  percent: number | null;
}

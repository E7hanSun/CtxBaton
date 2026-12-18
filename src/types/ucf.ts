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
  suggested_file_path: string | null;
  cli_launch_command: string | null;
  repo_snapshot: RepoSnapshot | null;
}

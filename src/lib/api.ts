import { invoke } from "@tauri-apps/api/core";
import type {
  HandoffOptions,
  HandoffPackage,
  SearchHit,
  Session,
  SessionDetail,
  SourceTool,
  SyncSummary,
  WorkspaceSummary,
} from "../types/ucf";

export const api = {
  syncSessions: () => invoke<SyncSummary>("sync_sessions"),

  listWorkspaces: () => invoke<WorkspaceSummary[]>("list_workspaces"),

  listSessions: (params: {
    toolFilter?: SourceTool | null;
    workspaceFilter?: string | null;
    includeArchived?: boolean;
    includeSubagents?: boolean;
    limit?: number;
  }) =>
    invoke<Session[]>("list_sessions", {
      toolFilter: params.toolFilter ?? null,
      workspaceFilter: params.workspaceFilter ?? null,
      includeArchived: params.includeArchived ?? true,
      includeSubagents: params.includeSubagents ?? false,
      limit: params.limit ?? 200,
    }),

  searchSessions: (query: string, toolFilter?: SourceTool | null, limit = 50) =>
    invoke<SearchHit[]>("search_sessions", {
      query,
      toolFilter: toolFilter ?? null,
      limit,
    }),

  getSessionDetail: (sessionId: string, maxEvents = 400) =>
    invoke<SessionDetail>("get_session_detail", {
      sessionId,
      maxEvents,
    }),

  generateHandoff: (sessionId: string, options: HandoffOptions) =>
    invoke<HandoffPackage>("generate_handoff", {
      sessionId,
      options,
    }),

  exportHandoffFile: (workspacePath: string, markdown: string) =>
    invoke<string>("export_handoff_file", {
      workspacePath,
      markdown,
    }),
};

import { invoke } from "@tauri-apps/api/core";
import type {
  AppSettings,
  ConfigHubSnapshot,
  ConfigSyncResult,
  DetectedIde,
  HandoffOptions,
  HandoffPackage,
  HandoffTarget,
  LaunchResult,
  RawTarget,
  RawTransferResult,
  SearchHit,
  Session,
  SessionDetail,
  SourceTool,
  SyncSummary,
  UpdateInfo,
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

  getSession: (sessionId: string) =>
    invoke<Session | null>("get_session", { sessionId }),

  getSessionDetail: (sessionId: string, maxEvents = 400) =>
    invoke<SessionDetail>("get_session_detail", {
      sessionId,
      maxEvents,
    }),

  getAutostartEnabled: () => invoke<boolean>("get_autostart_enabled"),

  setAutostartEnabled: (enabled: boolean) =>
    invoke<boolean>("set_autostart_enabled", { enabled }),

  getSettings: () => invoke<AppSettings>("get_settings"),

  saveSettings: (settings: AppSettings) =>
    invoke<void>("save_settings", { settings }),

  detectIdes: () => invoke<DetectedIde[]>("detect_ides"),

  openIdeApp: (tool: SourceTool) => invoke<void>("open_ide_app", { tool }),

  generateHandoff: (sessionId: string, options: HandoffOptions) =>
    invoke<HandoffPackage>("generate_handoff", {
      sessionId,
      options,
    }),

  launchHandoffTarget: (params: {
    target: HandoffTarget;
    workspacePath: string | null;
    title: string;
    markdown: string;
  }) =>
    invoke<LaunchResult>("launch_handoff_target", {
      target: params.target,
      workspacePath: params.workspacePath,
      title: params.title,
      markdown: params.markdown,
    }),

  rawNativeTransfer: (
    sessionId: string,
    target: RawTarget,
    launchNow: boolean
  ) =>
    invoke<RawTransferResult>("raw_native_transfer", {
      sessionId,
      target,
      launchNow,
    }),

  exportHandoffFile: (workspacePath: string, markdown: string) =>
    invoke<string>("export_handoff_file", {
      workspacePath,
      markdown,
    }),

  inspectConfigHub: (workspacePath: string) =>
    invoke<ConfigHubSnapshot>("inspect_config_hub", { workspacePath }),

  syncRules: (request: {
    workspace_path: string;
    content: string;
    targets: string[];
  }) => invoke<ConfigSyncResult>("sync_rules", { request }),

  syncMcp: (request: {
    workspace_path: string;
    name: string;
    command: string | null;
    args: string[];
    url: string | null;
    targets: string[];
  }) => invoke<ConfigSyncResult>("sync_mcp", { request }),

  getAppVersion: () => invoke<string>("get_app_version"),

  checkForUpdates: () => invoke<UpdateInfo>("check_for_updates"),

  installUpdate: () => invoke<void>("install_update"),
};

import { useEffect, useState } from "react";
import {
  Blocks,
  CheckCircle2,
  FileCode2,
  Plus,
  RefreshCw,
  Save,
  Server,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import { basename, SCRATCHPAD_WORKSPACE_ID } from "./ToolBadge";
import type {
  ConfigHubSnapshot,
  McpServerEntry,
  WorkspaceSummary,
} from "../types/ucf";

interface ConfigHubModalProps {
  workspaces: WorkspaceSummary[];
  initialWorkspace: string | null;
  onClose: () => void;
}

const MCP_TARGETS = [
  { id: "project_mcp", label: "Project .mcp.json" },
  { id: "claude_code", label: "Claude Code" },
  { id: "codex", label: "OpenAI Codex" },
  { id: "antigravity", label: "Antigravity" },
];

export function ConfigHubModal({
  workspaces,
  initialWorkspace,
  onClose,
}: ConfigHubModalProps) {
  const realWorkspaces = workspaces.filter(
    (w) => w.workspace_path !== SCRATCHPAD_WORKSPACE_ID
  );
  const [selectedWs, setSelectedWs] = useState<string>(
    (initialWorkspace && initialWorkspace !== SCRATCHPAD_WORKSPACE_ID
      ? initialWorkspace
      : realWorkspaces[0]?.workspace_path) || ""
  );
  const [tab, setTab] = useState<"rules" | "mcp">("rules");
  const [snapshot, setSnapshot] = useState<ConfigHubSnapshot | null>(null);
  const [loading, setLoading] = useState(false);

  // Rules editor state
  const [ruleContent, setRuleContent] = useState("");
  const [syncAgentsMd, setSyncAgentsMd] = useState(true);
  const [syncClaudeMd, setSyncClaudeMd] = useState(true);

  // MCP add/sync state
  const [mcpName, setMcpName] = useState("");
  const [mcpCommand, setMcpCommand] = useState("");
  const [mcpArgs, setMcpArgs] = useState("");
  const [mcpUrl, setMcpUrl] = useState("");
  const [mcpTargets, setMcpTargets] = useState<string[]>([
    "project_mcp",
    "codex",
  ]);

  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadSnapshot = async (ws: string) => {
    if (!ws) return;
    setLoading(true);
    setError(null);
    try {
      const snap = await api.inspectConfigHub(ws);
      setSnapshot(snap);
      const primary =
        snap.rules.find((r) => r.name === "AGENTS.md" && r.exists) ??
        snap.rules.find((r) => r.exists);
      setRuleContent(primary?.content ?? "");
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (selectedWs) {
      loadSnapshot(selectedWs);
    }
  }, [selectedWs]);

  const handleSyncRules = async () => {
    const targets: string[] = [];
    if (syncAgentsMd) targets.push("AGENTS.md");
    if (syncClaudeMd) targets.push("CLAUDE.md");
    if (!selectedWs || targets.length === 0) return;

    setError(null);
    setStatusMsg(null);
    try {
      const res = await api.syncRules({
        workspace_path: selectedWs,
        content: ruleContent,
        targets,
      });
      setStatusMsg(res.message);
      await loadSnapshot(selectedWs);
    } catch (e) {
      setError(String(e));
    }
  };

  const toggleMcpTarget = (id: string) => {
    setMcpTargets((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  };

  const prefillFromEntry = (entry: McpServerEntry) => {
    setMcpName(entry.name);
    setMcpCommand(entry.command ?? "");
    setMcpArgs(entry.args.join(" "));
    setMcpUrl(entry.url ?? "");
  };

  const handleSyncMcp = async () => {
    if (!selectedWs || !mcpName.trim() || mcpTargets.length === 0) return;
    setError(null);
    setStatusMsg(null);
    try {
      const args = mcpArgs
        .trim()
        .split(/\s+/)
        .filter((s) => s.length > 0);
      const res = await api.syncMcp({
        workspace_path: selectedWs,
        name: mcpName.trim(),
        command: mcpCommand.trim() || null,
        args,
        url: mcpUrl.trim() || null,
        targets: mcpTargets,
      });
      setStatusMsg(res.message);
      await loadSnapshot(selectedWs);
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-6">
      <div className="flex h-[86vh] w-full max-w-4xl flex-col overflow-hidden rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-slate-800 px-6 py-4">
          <div className="flex items-center gap-3">
            <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-emerald-500/15 text-emerald-400 border border-emerald-500/30">
              <Blocks className="h-4 w-4" />
            </div>
            <div>
              <h2 className="text-base font-semibold text-white">
                Config Hub — Rules & MCP Sync
              </h2>
              <p className="text-xs text-slate-400">
                Keep AGENTS.md, CLAUDE.md, and MCP servers unified across IDEs
                (auto-backups enabled).
              </p>
            </div>
          </div>
          <button
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 hover:bg-slate-800 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Workspace & Tab Bar */}
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-800 bg-slate-950/60 px-6 py-3">
          <div className="flex items-center gap-2 min-w-0 flex-1">
            <span className="text-xs text-slate-400 shrink-0">Workspace:</span>
            <select
              value={selectedWs}
              onChange={(e) => setSelectedWs(e.target.value)}
              className="max-w-md flex-1 rounded-lg border border-slate-800 bg-slate-900 px-3 py-1.5 text-xs text-slate-200 focus:border-indigo-500 focus:outline-none"
            >
              {realWorkspaces.map((ws) => (
                <option key={ws.workspace_path} value={ws.workspace_path}>
                  {basename(ws.workspace_path)} — {ws.workspace_path}
                </option>
              ))}
            </select>
            <button
              onClick={() => loadSnapshot(selectedWs)}
              disabled={loading}
              className="rounded-lg border border-slate-800 bg-slate-900 p-1.5 text-slate-400 hover:text-white"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`}
              />
            </button>
          </div>

          <div className="flex rounded-lg border border-slate-800 bg-slate-950 p-0.5 text-xs">
            <button
              onClick={() => setTab("rules")}
              className={`inline-flex items-center gap-1.5 rounded-md px-3 py-1 font-medium transition ${
                tab === "rules"
                  ? "bg-indigo-500 text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              <FileCode2 className="h-3.5 w-3.5" />
              Rules (AGENTS / CLAUDE)
            </button>
            <button
              onClick={() => setTab("mcp")}
              className={`inline-flex items-center gap-1.5 rounded-md px-3 py-1 font-medium transition ${
                tab === "mcp"
                  ? "bg-indigo-500 text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              <Server className="h-3.5 w-3.5" />
              MCP Servers ({snapshot?.mcp_servers.length ?? 0})
            </button>
          </div>
        </div>

        {/* Notifications */}
        {(error || statusMsg) && (
          <div className="px-6 pt-3">
            {error && (
              <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
                {error}
              </div>
            )}
            {statusMsg && (
              <div className="rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-300">
                {statusMsg}
              </div>
            )}
          </div>
        )}

        {/* Body */}
        {tab === "rules" ? (
          <div className="flex-1 overflow-hidden p-6 flex flex-col gap-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-2">
                {snapshot?.rules.map((r) => (
                  <button
                    key={r.name}
                    onClick={() => r.exists && setRuleContent(r.content)}
                    title={`Click to load ${r.name}`}
                    className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 text-xs ${
                      r.exists
                        ? "border-slate-700 bg-slate-800/80 text-slate-200 hover:border-indigo-500"
                        : "border-slate-800 bg-slate-950 text-slate-500"
                    }`}
                  >
                    <span
                      className={`h-1.5 w-1.5 rounded-full ${
                        r.exists ? "bg-emerald-400" : "bg-slate-600"
                      }`}
                    />
                    {r.name}
                    <span className="text-[10px] text-slate-500">
                      {r.exists ? `${r.size_bytes}B` : "missing"}
                    </span>
                  </button>
                ))}
                {snapshot?.rules_in_sync && (
                  <span className="inline-flex items-center gap-1 rounded-md bg-emerald-500/15 px-2 py-1 text-[11px] font-medium text-emerald-300">
                    <CheckCircle2 className="h-3 w-3" /> In Sync
                  </span>
                )}
              </div>

              <div className="flex items-center gap-4 text-xs text-slate-300">
                <label className="flex items-center gap-1.5 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={syncAgentsMd}
                    onChange={(e) => setSyncAgentsMd(e.target.checked)}
                    className="accent-indigo-500"
                  />
                  AGENTS.md
                </label>
                <label className="flex items-center gap-1.5 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={syncClaudeMd}
                    onChange={(e) => setSyncClaudeMd(e.target.checked)}
                    className="accent-indigo-500"
                  />
                  CLAUDE.md
                </label>
                <button
                  onClick={handleSyncRules}
                  disabled={!selectedWs}
                  className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-500 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-indigo-400 disabled:opacity-50"
                >
                  <Save className="h-3.5 w-3.5" />
                  Sync Rules
                </button>
              </div>
            </div>

            <textarea
              value={ruleContent}
              onChange={(e) => setRuleContent(e.target.value)}
              placeholder="# Project AI Instructions (Markdown)..."
              className="flex-1 w-full resize-none rounded-xl border border-slate-800 bg-slate-950 p-4 font-mono text-xs leading-relaxed text-slate-200 focus:border-indigo-500 focus:outline-none"
            />
          </div>
        ) : (
          <div className="flex-1 overflow-y-auto p-6 space-y-5 text-xs">
            {/* Discovered MCP Servers */}
            <div className="space-y-2">
              <div className="text-[11px] font-semibold uppercase tracking-wider text-slate-400">
                Discovered MCP Servers (click to load into sync form)
              </div>
              {!snapshot || snapshot.mcp_servers.length === 0 ? (
                <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 text-slate-500">
                  No MCP servers detected across project or global IDE configs.
                </div>
              ) : (
                <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
                  {snapshot.mcp_servers.map((srv) => (
                    <button
                      key={srv.name}
                      onClick={() => prefillFromEntry(srv)}
                      className="rounded-xl border border-slate-800 bg-slate-950/70 p-3 text-left hover:border-indigo-500/50 transition space-y-1.5"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-semibold text-white">
                          {srv.name}
                        </span>
                        <span className="rounded bg-slate-800 px-1.5 py-0.5 text-[10px] font-mono text-slate-400">
                          {srv.transport}
                        </span>
                      </div>
                      <div className="font-mono text-[11px] text-slate-400 truncate">
                        {srv.url
                          ? srv.url
                          : srv.command
                            ? `${srv.command} ${srv.args.join(" ")}`
                            : "(managed plugin)"}
                      </div>
                      <div className="flex flex-wrap gap-1 pt-0.5">
                        {srv.sources.map((src) => (
                          <span
                            key={src}
                            className="rounded-md bg-indigo-500/15 border border-indigo-500/25 px-1.5 py-0.5 text-[10px] text-indigo-300"
                          >
                            {src}
                          </span>
                        ))}
                      </div>
                    </button>
                  ))}
                </div>
              )}
            </div>

            {/* Add / Sync MCP Form */}
            <div className="rounded-xl border border-slate-800 bg-slate-950/70 p-4 space-y-3">
              <div className="flex items-center gap-1.5 text-sm font-semibold text-white">
                <Plus className="h-4 w-4 text-indigo-400" />
                Add or Sync MCP Server Across Tools
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-slate-400 mb-1">
                    Server Name
                  </label>
                  <input
                    type="text"
                    value={mcpName}
                    onChange={(e) => setMcpName(e.target.value)}
                    placeholder="e.g. context7"
                    className="w-full rounded-lg border border-slate-800 bg-slate-900 px-3 py-1.5 font-mono text-slate-200 focus:border-indigo-500 focus:outline-none"
                  />
                </div>
                <div>
                  <label className="block text-slate-400 mb-1">
                    HTTP URL (leave empty for stdio)
                  </label>
                  <input
                    type="text"
                    value={mcpUrl}
                    onChange={(e) => setMcpUrl(e.target.value)}
                    placeholder="https://..."
                    className="w-full rounded-lg border border-slate-800 bg-slate-900 px-3 py-1.5 font-mono text-slate-200 focus:border-indigo-500 focus:outline-none"
                  />
                </div>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-slate-400 mb-1">
                    Stdio Command
                  </label>
                  <input
                    type="text"
                    value={mcpCommand}
                    onChange={(e) => setMcpCommand(e.target.value)}
                    placeholder="npx"
                    className="w-full rounded-lg border border-slate-800 bg-slate-900 px-3 py-1.5 font-mono text-slate-200 focus:border-indigo-500 focus:outline-none"
                  />
                </div>
                <div>
                  <label className="block text-slate-400 mb-1">
                    Args (space-separated)
                  </label>
                  <input
                    type="text"
                    value={mcpArgs}
                    onChange={(e) => setMcpArgs(e.target.value)}
                    placeholder="-y @upstash/context7-mcp"
                    className="w-full rounded-lg border border-slate-800 bg-slate-900 px-3 py-1.5 font-mono text-slate-200 focus:border-indigo-500 focus:outline-none"
                  />
                </div>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
                <div className="flex flex-wrap items-center gap-3">
                  <span className="text-slate-400">Sync to:</span>
                  {MCP_TARGETS.map((t) => (
                    <label
                      key={t.id}
                      className="flex items-center gap-1.5 text-slate-300 cursor-pointer"
                    >
                      <input
                        type="checkbox"
                        checked={mcpTargets.includes(t.id)}
                        onChange={() => toggleMcpTarget(t.id)}
                        className="accent-indigo-500"
                      />
                      {t.label}
                    </label>
                  ))}
                </div>

                <button
                  onClick={handleSyncMcp}
                  disabled={!mcpName.trim() || mcpTargets.length === 0}
                  className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-500 px-4 py-2 text-xs font-semibold text-white hover:bg-indigo-400 disabled:opacity-50"
                >
                  <Save className="h-3.5 w-3.5" />
                  Sync MCP Server
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

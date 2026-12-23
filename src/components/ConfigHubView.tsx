import { useEffect, useState } from "react";
import {
  ArrowLeft,
  CheckCircle2,
  Plus,
  RefreshCw,
  Save,
} from "lucide-react";
import { api } from "../lib/api";
import { useI18n } from "../i18n";
import { basename, SCRATCHPAD_WORKSPACE_ID } from "./ToolBadge";
import type {
  ConfigHubSnapshot,
  McpServerEntry,
  WorkspaceSummary,
} from "../types/ucf";

interface ConfigHubViewProps {
  workspaces: WorkspaceSummary[];
  initialWorkspace: string | null;
  onBack: () => void;
}

const MCP_TARGETS = [
  { id: "project_mcp", label: ".mcp.json" },
  { id: "claude_code", label: "Claude Code" },
  { id: "claude_desktop", label: "Claude Desktop" },
  { id: "codex", label: "Codex" },
  { id: "antigravity", label: "Antigravity" },
];

export function ConfigHubView({
  workspaces,
  initialWorkspace,
  onBack,
}: ConfigHubViewProps) {
  const { t } = useI18n();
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

  const [ruleContent, setRuleContent] = useState("");
  const [syncAgentsMd, setSyncAgentsMd] = useState(true);
  const [syncClaudeMd, setSyncClaudeMd] = useState(true);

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
    if (selectedWs) loadSnapshot(selectedWs);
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
    <div className="flex flex-1 flex-col overflow-hidden bg-[var(--bg)] select-text">
      {/* Sub-header */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--separator)] px-6 py-3.5">
        <div className="flex items-center gap-3">
          <button
            onClick={onBack}
            className="inline-flex items-center gap-1 rounded-[7px] border border-[var(--separator)] bg-[var(--bg-2)] px-2.5 py-1 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)]"
          >
            <ArrowLeft className="h-3.5 w-3.5" />
            {t("back")}
          </button>
          <div>
            <h2 className="text-[14px] font-semibold text-[var(--label)]">
              {t("configHubTitle")}
            </h2>
            <p className="text-[11.5px] text-[var(--label-2)]">
              {t("configHubSubtitle")}
            </p>
          </div>
        </div>

        <div className="inline-flex rounded-lg bg-[var(--fill-2)] p-0.5 text-[12px]">
          <button
            onClick={() => setTab("rules")}
            className={`rounded-[6px] px-3 py-1 font-medium transition ${
              tab === "rules"
                ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                : "text-[var(--label-2)] hover:text-[var(--label)]"
            }`}
          >
            {t("rulesTab")}
          </button>
          <button
            onClick={() => setTab("mcp")}
            className={`rounded-[6px] px-3 py-1 font-medium transition ${
              tab === "mcp"
                ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                : "text-[var(--label-2)] hover:text-[var(--label)]"
            }`}
          >
            {t("mcpTab")} ({snapshot?.mcp_servers.length ?? 0})
          </button>
        </div>
      </div>

      {/* Workspace selector strip */}
      <div className="flex items-center gap-2.5 border-b border-[var(--separator)] bg-[var(--bg-2)]/60 px-6 py-2.5">
        <span className="text-[12px] text-[var(--label-2)]">
          {t("workspaceLabel")}
        </span>
        <select
          value={selectedWs}
          onChange={(e) => setSelectedWs(e.target.value)}
          className="max-w-lg flex-1 rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1 text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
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
          className="rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] p-1.5 text-[var(--label-2)] hover:text-[var(--label)]"
        >
          <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
        </button>
      </div>

      {(error || statusMsg) && (
        <div className="px-6 pt-3">
          {error && (
            <div className="rounded-[9px] border border-[var(--red)]/30 bg-[var(--red)]/10 px-3 py-2 text-[12px] text-[var(--red)]">
              {error}
            </div>
          )}
          {statusMsg && (
            <div className="rounded-[9px] border border-[var(--green)]/30 bg-[var(--green)]/10 px-3 py-2 text-[12px] text-[var(--green)]">
              {statusMsg}
            </div>
          )}
        </div>
      )}

      {tab === "rules" ? (
        <div className="flex-1 overflow-hidden px-6 py-4 flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              {snapshot?.rules.map((r) => (
                <button
                  key={r.name}
                  onClick={() => r.exists && setRuleContent(r.content)}
                  className={`inline-flex items-center gap-1.5 rounded-[7px] border px-2.5 py-1 text-[12px] ${
                    r.exists
                      ? "border-[var(--separator)] bg-[var(--bg-2)] text-[var(--label)] hover:border-[var(--accent)]"
                      : "border-[var(--separator)] bg-transparent text-[var(--label-3)]"
                  }`}
                >
                  <span
                    className={`h-1.5 w-1.5 rounded-full ${
                      r.exists ? "bg-[var(--green)]" : "bg-[var(--fill)]"
                    }`}
                  />
                  {r.name}
                  <span className="text-[10.5px] text-[var(--label-3)]">
                    {r.exists ? `${r.size_bytes}B` : t("missing")}
                  </span>
                </button>
              ))}
              {snapshot?.rules_in_sync && (
                <span className="inline-flex items-center gap-1 text-[11.5px] font-medium text-[var(--green)]">
                  <CheckCircle2 className="h-3.5 w-3.5" />
                  {t("inSync")}
                </span>
              )}
            </div>

            <div className="flex items-center gap-3 text-[12px] text-[var(--label-2)] select-none">
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={syncAgentsMd}
                  onChange={(e) => setSyncAgentsMd(e.target.checked)}
                  className="accent-[var(--accent)]"
                />
                AGENTS.md
              </label>
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={syncClaudeMd}
                  onChange={(e) => setSyncClaudeMd(e.target.checked)}
                  className="accent-[var(--accent)]"
                />
                CLAUDE.md
              </label>
              <button
                onClick={handleSyncRules}
                disabled={!selectedWs}
                className="inline-flex items-center gap-1.5 rounded-[8px] bg-[var(--accent-fill)] px-3.5 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50"
              >
                <Save className="h-3.5 w-3.5" />
                {t("syncRules")}
              </button>
            </div>
          </div>

          <textarea
            value={ruleContent}
            onChange={(e) => setRuleContent(e.target.value)}
            className="flex-1 w-full resize-none rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] p-4 font-mono text-[12px] leading-relaxed text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
          />
        </div>
      ) : (
        <div className="flex-1 overflow-y-auto px-6 py-4 space-y-5 text-[12.5px]">
          <div className="space-y-2">
            <div className="text-[11.5px] font-semibold text-[var(--label-2)]">
              {t("discoveredMcp")}
            </div>
            {!snapshot || snapshot.mcp_servers.length === 0 ? (
              <div className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] p-4 text-[var(--label-3)]">
                {t("noMcpFound")}
              </div>
            ) : (
              <div className="grid grid-cols-2 gap-2.5">
                {snapshot.mcp_servers.map((srv) => (
                  <button
                    key={srv.name}
                    onClick={() => prefillFromEntry(srv)}
                    className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] p-3 text-left hover:border-[var(--accent)] transition space-y-1"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-semibold text-[var(--label)]">
                        {srv.name}
                      </span>
                      <span className="text-[10.5px] font-mono text-[var(--label-3)]">
                        {srv.transport}
                      </span>
                    </div>
                    <div className="font-mono text-[11px] text-[var(--label-2)] truncate">
                      {srv.url
                        ? srv.url
                        : srv.command
                          ? `${srv.command} ${srv.args.join(" ")}`
                          : "plugin"}
                    </div>
                    <div className="flex flex-wrap gap-1 pt-0.5">
                      {srv.sources.map((src) => (
                        <span
                          key={src}
                          className="rounded bg-[var(--fill-2)] px-1.5 py-0.5 text-[10px] text-[var(--label-2)]"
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

          <div className="rounded-[12px] border border-[var(--separator)] bg-[var(--bg-2)] p-4 space-y-3">
            <div className="flex items-center gap-1.5 font-semibold text-[var(--label)]">
              <Plus className="h-4 w-4 text-[var(--accent)]" />
              {t("addOrSyncMcp")}
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                  {t("serverName")}
                </label>
                <input
                  type="text"
                  value={mcpName}
                  onChange={(e) => setMcpName(e.target.value)}
                  placeholder="context7"
                  className="w-full rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1.5 font-mono text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                />
              </div>
              <div>
                <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                  {t("httpUrl")}
                </label>
                <input
                  type="text"
                  value={mcpUrl}
                  onChange={(e) => setMcpUrl(e.target.value)}
                  placeholder="https://..."
                  className="w-full rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1.5 font-mono text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                />
              </div>
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                  {t("stdioCmd")}
                </label>
                <input
                  type="text"
                  value={mcpCommand}
                  onChange={(e) => setMcpCommand(e.target.value)}
                  placeholder="npx"
                  className="w-full rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1.5 font-mono text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                />
              </div>
              <div>
                <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                  {t("stdioArgs")}
                </label>
                <input
                  type="text"
                  value={mcpArgs}
                  onChange={(e) => setMcpArgs(e.target.value)}
                  placeholder="-y @upstash/context7-mcp"
                  className="w-full rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1.5 font-mono text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                />
              </div>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              <div className="flex flex-wrap items-center gap-3 text-[12px] text-[var(--label-2)] select-none">
                <span>{t("syncTargets")}:</span>
                {MCP_TARGETS.map((item) => (
                  <label
                    key={item.id}
                    className="inline-flex items-center gap-1.5 cursor-pointer"
                  >
                    <input
                      type="checkbox"
                      checked={mcpTargets.includes(item.id)}
                      onChange={() => toggleMcpTarget(item.id)}
                      className="accent-[var(--accent)]"
                    />
                    {item.label}
                  </label>
                ))}
              </div>
              <button
                onClick={handleSyncMcp}
                disabled={!mcpName.trim() || mcpTargets.length === 0}
                className="inline-flex items-center gap-1.5 rounded-[8px] bg-[var(--accent-fill)] px-3.5 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50"
              >
                <Save className="h-3.5 w-3.5" />
                {t("syncMcpBtn")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

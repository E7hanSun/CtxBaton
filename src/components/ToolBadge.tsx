import type { SourceTool } from "../types/ucf";

const TOOL_META: Record<
  SourceTool,
  { label: string; short: string; badgeClass: string; dotClass: string }
> = {
  claude_code: {
    label: "Claude Code",
    short: "CC",
    badgeClass: "bg-amber-500/15 text-amber-300 border-amber-500/30",
    dotClass: "bg-amber-400",
  },
  codex: {
    label: "OpenAI Codex",
    short: "Codex",
    badgeClass: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30",
    dotClass: "bg-emerald-400",
  },
  antigravity: {
    label: "Antigravity",
    short: "AGY",
    badgeClass: "bg-indigo-500/15 text-indigo-300 border-indigo-500/30",
    dotClass: "bg-indigo-400",
  },
};

export function ToolBadge({
  tool,
  compact = false,
}: {
  tool: SourceTool;
  compact?: boolean;
}) {
  const meta = TOOL_META[tool];
  return (
    <span
      className={`inline-flex items-center gap-1.5 rounded-md border px-1.5 py-0.5 text-[11px] font-medium ${meta.badgeClass}`}
    >
      <span className={`h-1.5 w-1.5 rounded-full ${meta.dotClass}`} />
      {compact ? meta.short : meta.label}
    </span>
  );
}

export function ToolDot({ tool }: { tool: SourceTool }) {
  return (
    <span
      title={TOOL_META[tool].label}
      className={`inline-block h-2 w-2 rounded-full ${TOOL_META[tool].dotClass}`}
    />
  );
}

export function formatRelativeTime(ms: number): string {
  if (!ms || ms <= 0) return "";
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (diffSec < 60) return "just now";
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m ago`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h ago`;
  if (diffSec < 86400 * 30) return `${Math.floor(diffSec / 86400)}d ago`;
  return new Date(ms).toLocaleDateString();
}

export function formatTokens(tokens: number): string {
  if (!tokens) return "";
  if (tokens >= 1_000_000) return `${(tokens / 1_000_000).toFixed(1)}M tok`;
  if (tokens >= 1_000) return `${(tokens / 1_000).toFixed(1)}k tok`;
  return `${tokens} tok`;
}

export const SCRATCHPAD_WORKSPACE_ID = "__scratchpad__";

export function basename(path: string | null): string {
  if (!path) return "No Workspace";
  if (path === SCRATCHPAD_WORKSPACE_ID) return "Scratchpad (Temp)";
  const parts = path.replace(/\/+$/, "").split("/");
  return parts[parts.length - 1] || path;
}

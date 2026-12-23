import type { MessageKey } from "../i18n";

export const SCRATCHPAD_WORKSPACE_ID = "__scratchpad__";

export function formatRelativeTimeLocalized(
  ms: number,
  t: (key: MessageKey, vars?: Record<string, string | number>) => string
): string {
  if (!ms || ms <= 0) return "";
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (diffSec < 60) return t("justNow");
  if (diffSec < 3600) return t("minutesAgo", { n: Math.floor(diffSec / 60) });
  if (diffSec < 86400) return t("hoursAgo", { n: Math.floor(diffSec / 3600) });
  if (diffSec < 86400 * 30) {
    return t("daysAgo", { n: Math.floor(diffSec / 86400) });
  }
  return new Date(ms).toLocaleDateString();
}

export function formatTokens(tokens: number): string {
  if (!tokens) return "";
  if (tokens >= 1_000_000) return `${(tokens / 1_000_000).toFixed(1)}M tok`;
  if (tokens >= 1_000) return `${(tokens / 1_000).toFixed(1)}k tok`;
  return `${tokens} tok`;
}

export function basename(
  path: string | null,
  scratchpadLabel = "Scratchpad",
  emptyLabel = "No Workspace"
): string {
  if (!path) return emptyLabel;
  if (path === SCRATCHPAD_WORKSPACE_ID) return scratchpadLabel;
  const parts = path.replace(/[\\/]+$/, "").split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

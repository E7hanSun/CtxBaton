import { useEffect, useMemo, useState } from "react";
import {
  ArrowRight,
  Command,
  Rocket,
  SlidersHorizontal,
  X,
  Zap,
} from "lucide-react";
import { api } from "../lib/api";
import { basename, formatRelativeTime, ToolBadge } from "./ToolBadge";
import type { HandoffTarget, Session } from "../types/ucf";

interface QuickHandoffPaletteProps {
  sessions: Session[];
  onClose: () => void;
  onOpenStudio: (session: Session) => void;
}

const TARGETS: { id: HandoffTarget; label: string }[] = [
  { id: "claude_code", label: "Claude Code" },
  { id: "codex", label: "Codex" },
  { id: "antigravity", label: "Antigravity" },
];

export function QuickHandoffPalette({
  sessions,
  onClose,
  onOpenStudio,
}: QuickHandoffPaletteProps) {
  const [filter, setFilter] = useState("");
  const [selectedIdx, setSelectedIdx] = useState(0);
  const [launchingTarget, setLaunchingTarget] = useState<HandoffTarget | null>(
    null
  );
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const recentSessions = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const list = sessions.filter((s) => !s.parent_session_id);
    if (!q) return list.slice(0, 10);
    return list
      .filter(
        (s) =>
          s.title.toLowerCase().includes(q) ||
          (s.workspace_path ?? "").toLowerCase().includes(q)
      )
      .slice(0, 10);
  }, [sessions, filter]);

  const activeSession = recentSessions[selectedIdx] ?? recentSessions[0] ?? null;

  useEffect(() => {
    setSelectedIdx(0);
  }, [filter]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIdx((i) =>
          recentSessions.length ? (i + 1) % recentSessions.length : 0
        );
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIdx((i) =>
          recentSessions.length
            ? (i - 1 + recentSessions.length) % recentSessions.length
            : 0
        );
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, recentSessions.length]);

  const handleQuickLaunch = async (target: HandoffTarget) => {
    if (!activeSession) return;
    setLaunchingTarget(target);
    setError(null);
    setStatusMsg(null);
    try {
      const pkg = await api.generateHandoff(activeSession.id, {
        target,
        include_git_snapshot: true,
        include_artifacts: true,
        max_recent_turns: 10,
        custom_next_step: null,
        use_llm: false,
      });
      const res = await api.launchHandoffTarget({
        target,
        workspacePath: activeSession.workspace_path,
        title: activeSession.title,
        markdown: pkg.markdown,
      });
      setStatusMsg(res.message);
    } catch (e) {
      setError(String(e));
    } finally {
      setLaunchingTarget(null);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center bg-black/70 backdrop-blur-sm pt-20 px-4">
      <div className="w-full max-w-2xl overflow-hidden rounded-2xl border border-indigo-500/30 bg-slate-900 shadow-2xl">
        {/* Top bar */}
        <div className="flex items-center gap-2.5 border-b border-slate-800 px-4 py-3">
          <Zap className="h-4 w-4 text-indigo-400 shrink-0" />
          <input
            autoFocus
            type="text"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="Quick Handoff — filter recent sessions or repositories..."
            className="flex-1 bg-transparent text-sm text-white placeholder:text-slate-500 focus:outline-none"
          />
          <span className="hidden sm:inline-flex items-center gap-1 rounded bg-slate-800 px-1.5 py-0.5 text-[10px] text-slate-400">
            <Command className="h-2.5 w-2.5" />⇧H
          </span>
          <button
            onClick={onClose}
            className="rounded-lg p-1 text-slate-400 hover:bg-slate-800 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Recent sessions */}
        <div className="max-h-72 overflow-y-auto divide-y divide-slate-800/60">
          {recentSessions.length === 0 ? (
            <div className="p-6 text-center text-xs text-slate-500">
              No matching recent sessions.
            </div>
          ) : (
            recentSessions.map((s, idx) => {
              const selected = idx === selectedIdx;
              return (
                <button
                  key={s.id}
                  onClick={() => setSelectedIdx(idx)}
                  className={`flex w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition ${
                    selected
                      ? "bg-indigo-500/15"
                      : "hover:bg-slate-800/40"
                  }`}
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <ToolBadge tool={s.source_tool} compact />
                      <span className="truncate text-xs font-medium text-slate-100">
                        {s.title}
                      </span>
                    </div>
                    <div className="mt-0.5 text-[11px] text-slate-500 truncate">
                      {basename(s.workspace_path)}
                      {s.git_branch ? ` · ${s.git_branch}` : ""}
                    </div>
                  </div>
                  <span className="shrink-0 text-[10px] text-slate-500">
                    {formatRelativeTime(s.updated_at)}
                  </span>
                </button>
              );
            })
          )}
        </div>

        {/* Action Strip */}
        {activeSession && (
          <div className="border-t border-slate-800 bg-slate-950/70 px-4 py-3 space-y-2.5">
            {error && (
              <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-1.5 text-xs text-rose-300">
                {error}
              </div>
            )}
            {statusMsg && (
              <div className="rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-1.5 text-xs text-emerald-300">
                {statusMsg}
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <span className="text-[11px] text-slate-400 mr-1 inline-flex items-center gap-1">
                  <ArrowRight className="h-3 w-3" /> Instant Launch:
                </span>
                {TARGETS.map((t) => (
                  <button
                    key={t.id}
                    disabled={launchingTarget !== null}
                    onClick={() => handleQuickLaunch(t.id)}
                    className="inline-flex items-center gap-1 rounded-lg bg-indigo-500/20 border border-indigo-500/30 px-2.5 py-1.5 text-xs font-medium text-indigo-200 hover:bg-indigo-500 hover:text-white transition disabled:opacity-50"
                  >
                    <Rocket className="h-3 w-3" />
                    {launchingTarget === t.id ? "..." : t.label}
                  </button>
                ))}
              </div>

              <button
                onClick={() => {
                  onClose();
                  onOpenStudio(activeSession);
                }}
                className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700"
              >
                <SlidersHorizontal className="h-3 w-3" />
                Open in Studio
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

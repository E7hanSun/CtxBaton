import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertCircle,
  ArrowRightLeft,
  Blocks,
  Clock,
  FileText,
  FolderGit2,
  GitBranch,
  Layers,
  MessageSquare,
  RefreshCw,
  Search,
  Settings,
  Sparkles,
  StickyNote,
  Terminal,
  Wrench,
  X,
  Zap,
} from "lucide-react";
import { api } from "./lib/api";
import {
  basename,
  formatRelativeTime,
  formatTokens,
  SCRATCHPAD_WORKSPACE_ID,
  ToolBadge,
  ToolDot,
} from "./components/ToolBadge";
import { ConfigHubModal } from "./components/ConfigHubModal";
import { HandoffModal } from "./components/HandoffModal";
import { QuickHandoffPalette } from "./components/QuickHandoffPalette";
import { SettingsModal } from "./components/SettingsModal";
import type {
  Event,
  SearchHit,
  Session,
  SessionDetail,
  SourceTool,
  SyncSummary,
  WorkspaceSummary,
} from "./types/ucf";
import "./App.css";

const TOOL_FILTERS: { id: SourceTool | null; label: string }[] = [
  { id: null, label: "All Tools" },
  { id: "claude_code", label: "Claude Code" },
  { id: "codex", label: "Codex" },
  { id: "antigravity", label: "Antigravity" },
];

function App() {
  const [syncing, setSyncing] = useState(false);
  const [syncSummary, setSyncSummary] = useState<SyncSummary | null>(null);
  const [workspaces, setWorkspaces] = useState<WorkspaceSummary[]>([]);
  const [sessions, setSessions] = useState<Session[]>([]);
  const [searchHits, setSearchHits] = useState<SearchHit[] | null>(null);

  const [toolFilter, setToolFilter] = useState<SourceTool | null>(null);
  const [workspaceFilter, setWorkspaceFilter] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const [detail, setDetail] = useState<SessionDetail | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [activeTab, setActiveTab] = useState<"conversation" | "artifacts">(
    "conversation"
  );
  const [showHandoff, setShowHandoff] = useState(false);
  const [showQuickPalette, setShowQuickPalette] = useState(false);
  const [showConfigHub, setShowConfigHub] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [showToolOutputs, setShowToolOutputs] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const searchInputRef = useRef<HTMLInputElement>(null);

  const loadListAndWorkspaces = useCallback(async () => {
    try {
      const [ws, list] = await Promise.all([
        api.listWorkspaces(),
        api.listSessions({
          toolFilter,
          workspaceFilter,
          includeArchived: true,
          includeSubagents: false,
          limit: 300,
        }),
      ]);
      setWorkspaces(ws);
      setSessions(list);
      setSelectedId((prev) =>
        prev && list.some((s) => s.id === prev) ? prev : (list[0]?.id ?? null)
      );
    } catch (e) {
      setError(String(e));
    }
  }, [toolFilter, workspaceFilter]);

  const handleSync = useCallback(async () => {
    setSyncing(true);
    setError(null);
    try {
      const summary = await api.syncSessions();
      setSyncSummary(summary);
      await loadListAndWorkspaces();
    } catch (e) {
      setError(String(e));
    } finally {
      setSyncing(false);
    }
  }, [loadListAndWorkspaces]);

  // Initial sync on mount
  useEffect(() => {
    handleSync();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Reload when filters change
  useEffect(() => {
    loadListAndWorkspaces();
  }, [loadListAndWorkspaces]);

  // Keyboard shortcuts: Cmd/Ctrl+K for search, Cmd/Ctrl+Shift+H for Quick Handoff
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        searchInputRef.current?.focus();
      } else if (
        (e.metaKey || e.ctrlKey) &&
        e.shiftKey &&
        e.key.toLowerCase() === "h"
      ) {
        e.preventDefault();
        setShowQuickPalette((prev) => !prev);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Listen to backend file watcher & global shortcut / tray events
  useEffect(() => {
    let unlistenSync: (() => void) | null = null;
    let unlistenQuick: (() => void) | null = null;

    listen<SyncSummary>("ctxbaton://sessions-updated", (event) => {
      setSyncSummary(event.payload);
      loadListAndWorkspaces();
    })
      .then((fn) => {
        unlistenSync = fn;
      })
      .catch(() => {});

    listen("ctxbaton://quick-handoff", () => {
      setShowQuickPalette(true);
    })
      .then((fn) => {
        unlistenQuick = fn;
      })
      .catch(() => {});

    return () => {
      unlistenSync?.();
      unlistenQuick?.();
    };
  }, [loadListAndWorkspaces]);

  // Debounced FTS5 search
  useEffect(() => {
    const q = searchQuery.trim();
    if (!q) {
      setSearchHits(null);
      return;
    }
    const timer = setTimeout(async () => {
      try {
        const hits = await api.searchSessions(q, toolFilter, 60);
        setSearchHits(hits);
        if (hits.length > 0) {
          setSelectedId(hits[0].session.id);
        }
      } catch (e) {
        setError(String(e));
      }
    }, 180);
    return () => clearTimeout(timer);
  }, [searchQuery, toolFilter]);

  // Load detail for selected session
  useEffect(() => {
    if (!selectedId) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setLoadingDetail(true);
    setActiveTab("conversation");
    api
      .getSessionDetail(selectedId, 300)
      .then((d) => {
        if (!cancelled) setDetail(d);
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      })
      .finally(() => {
        if (!cancelled) setLoadingDetail(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedId]);

  const displayedItems = useMemo(() => {
    if (searchHits !== null) {
      return searchHits.map((h) => ({ session: h.session, snippet: h.snippet }));
    }
    return sessions.map((s) => ({ session: s, snippet: null as string | null }));
  }, [searchHits, sessions]);

  const visibleEvents = useMemo(() => {
    if (!detail) return [];
    if (showToolOutputs) return detail.events;
    return detail.events.filter(
      (e) => e.role !== "tool" || e.tool_name !== "tool_output" || e.is_error
    );
  }, [detail, showToolOutputs]);

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-slate-950 text-slate-100 select-none">
      {/* Left Sidebar: Sources & Workspaces */}
      <aside className="flex w-60 shrink-0 flex-col border-r border-slate-800/80 bg-slate-950">
        <div className="flex items-center justify-between border-b border-slate-800/80 px-4 py-3.5">
          <div className="flex items-center gap-2">
            <div className="flex h-7 w-7 items-center justify-center rounded-lg bg-indigo-500/20 text-indigo-400 border border-indigo-500/30">
              <ArrowRightLeft className="h-4 w-4" />
            </div>
            <div>
              <div className="text-sm font-semibold tracking-tight text-white">
                CtxBaton
              </div>
              <div className="text-[10px] text-slate-500">
                Cross-IDE Context Hub
              </div>
            </div>
          </div>
          <div className="flex items-center gap-1">
            <button
              onClick={() => setShowQuickPalette(true)}
              title="Quick Handoff (⌘⇧H)"
              className="rounded-lg border border-indigo-500/30 bg-indigo-500/15 p-1.5 text-indigo-300 hover:bg-indigo-500/25 hover:text-white"
            >
              <Zap className="h-3.5 w-3.5" />
            </button>
            <button
              onClick={() => setShowConfigHub(true)}
              title="Config Hub (Rules & MCP Sync)"
              className="rounded-lg border border-slate-800 bg-slate-900 p-1.5 text-slate-400 hover:border-slate-700 hover:text-white"
            >
              <Blocks className="h-3.5 w-3.5" />
            </button>
            <button
              onClick={() => setShowSettings(true)}
              title="Settings (LLM & Launcher)"
              className="rounded-lg border border-slate-800 bg-slate-900 p-1.5 text-slate-400 hover:border-slate-700 hover:text-white"
            >
              <Settings className="h-3.5 w-3.5" />
            </button>
            <button
              onClick={handleSync}
              disabled={syncing}
              title="Re-scan local IDE sessions"
              className="rounded-lg border border-slate-800 bg-slate-900 p-1.5 text-slate-400 hover:border-slate-700 hover:text-white disabled:opacity-50"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${syncing ? "animate-spin" : ""}`} />
            </button>
          </div>
        </div>

        {/* Source Filters */}
        <div className="border-b border-slate-800/80 p-3 space-y-1">
          <div className="px-2 pb-1 text-[10px] font-semibold uppercase tracking-wider text-slate-500">
            Sources
          </div>
          {TOOL_FILTERS.map((f) => {
            const count =
              f.id === null
                ? syncSummary?.total_sessions
                : f.id === "claude_code"
                  ? syncSummary?.claude_code_count
                  : f.id === "codex"
                    ? syncSummary?.codex_count
                    : syncSummary?.antigravity_count;
            const active = toolFilter === f.id;
            return (
              <button
                key={f.label}
                onClick={() => setToolFilter(f.id)}
                className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs font-medium transition ${
                  active
                    ? "bg-indigo-500/15 text-indigo-300 border border-indigo-500/30"
                    : "text-slate-400 hover:bg-slate-900 hover:text-slate-200 border border-transparent"
                }`}
              >
                <span className="flex items-center gap-2">
                  {f.id ? (
                    <ToolDot tool={f.id} />
                  ) : (
                    <Layers className="h-3.5 w-3.5 text-slate-500" />
                  )}
                  {f.label}
                </span>
                {count !== undefined && (
                  <span className="text-[11px] text-slate-500">{count}</span>
                )}
              </button>
            );
          })}
        </div>

        {/* Workspaces */}
        <div className="flex-1 overflow-y-auto p-3 space-y-1">
          <div className="flex items-center justify-between px-2 pb-1">
            <span className="text-[10px] font-semibold uppercase tracking-wider text-slate-500">
              Workspaces ({workspaces.length})
            </span>
            {workspaceFilter && (
              <button
                onClick={() => setWorkspaceFilter(null)}
                className="text-[10px] text-indigo-400 hover:text-indigo-300"
              >
                Clear
              </button>
            )}
          </div>
          {workspaces.map((ws) => {
            const active = workspaceFilter === ws.workspace_path;
            const isScratch = ws.workspace_path === SCRATCHPAD_WORKSPACE_ID;
            return (
              <button
                key={ws.workspace_path}
                onClick={() =>
                  setWorkspaceFilter(active ? null : ws.workspace_path)
                }
                title={
                  isScratch
                    ? "Temporary & non-project sessions (e.g. Documents/Codex, /tmp, /)"
                    : ws.workspace_path
                }
                className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs transition ${
                  active
                    ? "bg-slate-800 text-white"
                    : isScratch
                      ? "text-slate-500 hover:bg-slate-900 hover:text-slate-300 border-t border-slate-800/70 mt-2 pt-2.5 rounded-t-none"
                      : "text-slate-400 hover:bg-slate-900 hover:text-slate-200"
                }`}
              >
                <span className="flex items-center gap-2 min-w-0">
                  {isScratch ? (
                    <StickyNote className="h-3.5 w-3.5 shrink-0 text-slate-500" />
                  ) : (
                    <FolderGit2 className="h-3.5 w-3.5 shrink-0 text-slate-500" />
                  )}
                  <span className={`truncate ${isScratch ? "italic" : ""}`}>
                    {basename(ws.workspace_path)}
                  </span>
                </span>
                <span className="flex items-center gap-1 shrink-0 ml-2">
                  {ws.tools.map((t) => (
                    <ToolDot key={t} tool={t} />
                  ))}
                  <span className="text-[10px] text-slate-500 ml-1">
                    {ws.session_count}
                  </span>
                </span>
              </button>
            );
          })}
        </div>

        {/* Sync Footer */}
        <div className="border-t border-slate-800/80 px-4 py-2.5 text-[11px] text-slate-500 flex items-center justify-between">
          <span className="inline-flex items-center gap-1.5">
            <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
            {syncing
              ? "Indexing..."
              : syncSummary
                ? `Live · ${syncSummary.total_sessions}`
                : "Live"}
          </span>
          {syncSummary && !syncing && (
            <span>{syncSummary.duration_ms}ms</span>
          )}
        </div>
      </aside>

      {/* Middle Column: Search & Session Timeline */}
      <section className="flex w-[352px] shrink-0 flex-col border-r border-slate-800/80 bg-slate-900/40">
        <div className="border-b border-slate-800/80 p-3">
          <div className="relative">
            <Search className="pointer-events-none absolute left-3 top-2.5 h-3.5 w-3.5 text-slate-500" />
            <input
              ref={searchInputRef}
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="FTS5 search sessions... (⌘K)"
              className="w-full rounded-lg border border-slate-800 bg-slate-950 py-2 pl-8 pr-8 text-xs text-slate-200 placeholder:text-slate-500 focus:border-indigo-500 focus:outline-none"
            />
            {searchQuery && (
              <button
                onClick={() => setSearchQuery("")}
                className="absolute right-2.5 top-2.5 text-slate-500 hover:text-slate-300"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
          {error && (
            <div className="mt-2 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-[11px] text-rose-300">
              {error}
            </div>
          )}
        </div>

        <div className="flex-1 overflow-y-auto divide-y divide-slate-800/60">
          {displayedItems.length === 0 ? (
            <div className="p-8 text-center text-xs text-slate-500">
              {syncing ? "Scanning local IDE sessions..." : "No sessions found."}
            </div>
          ) : (
            displayedItems.map(({ session, snippet }) => {
              const selected = session.id === selectedId;
              return (
                <button
                  key={session.id}
                  onClick={() => setSelectedId(session.id)}
                  className={`block w-full px-4 py-3 text-left transition ${
                    selected
                      ? "bg-indigo-500/10 border-l-2 border-l-indigo-400"
                      : "hover:bg-slate-800/40 border-l-2 border-l-transparent"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2 mb-1">
                    <ToolBadge tool={session.source_tool} compact />
                    <span className="inline-flex items-center gap-1 text-[10px] text-slate-500">
                      <Clock className="h-2.5 w-2.5" />
                      {formatRelativeTime(session.updated_at)}
                    </span>
                  </div>
                  <div className="text-xs font-medium text-slate-100 line-clamp-2 leading-snug">
                    {session.title}
                  </div>
                  {snippet ? (
                    <div
                      className="mt-1.5 text-[11px] text-slate-400 line-clamp-2 [&>mark]:bg-indigo-500/30 [&>mark]:text-indigo-200 [&>mark]:rounded [&>mark]:px-0.5"
                      dangerouslySetInnerHTML={{ __html: snippet }}
                    />
                  ) : (
                    <div className="mt-1.5 flex items-center gap-2 text-[10px] text-slate-500 truncate">
                      <span className="truncate">
                        {basename(session.workspace_path)}
                      </span>
                      {session.token_estimate > 0 && (
                        <span>· {formatTokens(session.token_estimate)}</span>
                      )}
                      {session.is_archived && (
                        <span className="rounded bg-slate-800 px-1 py-0.5 text-[9px] text-slate-400">
                          archived
                        </span>
                      )}
                    </div>
                  )}
                </button>
              );
            })
          )}
        </div>
      </section>

      {/* Right Column: Session Inspector */}
      <main className="flex flex-1 flex-col overflow-hidden bg-slate-950 select-text">
        {!detail ? (
          <div className="flex flex-1 flex-col items-center justify-center text-slate-500 gap-2">
            <MessageSquare className="h-8 w-8 text-slate-700" />
            <p className="text-sm">
              {loadingDetail
                ? "Loading session detail..."
                : "Select a session to inspect or hand off"}
            </p>
          </div>
        ) : (
          <>
            {/* Session Header */}
            <header className="border-b border-slate-800/80 px-6 py-4 bg-slate-900/30">
              <div className="flex items-start justify-between gap-4">
                <div className="min-w-0 space-y-1.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <ToolBadge tool={detail.session.source_tool} />
                    {detail.session.model && (
                      <span className="rounded-md bg-slate-800 px-2 py-0.5 text-[11px] font-mono text-slate-300">
                        {detail.session.model}
                      </span>
                    )}
                    {detail.session.git_branch && (
                      <span className="inline-flex items-center gap-1 rounded-md bg-slate-800/80 px-2 py-0.5 text-[11px] text-slate-300">
                        <GitBranch className="h-3 w-3 text-slate-400" />
                        {detail.session.git_branch}
                      </span>
                    )}
                    {detail.session.token_estimate > 0 && (
                      <span className="text-[11px] text-slate-400">
                        {formatTokens(detail.session.token_estimate)}
                      </span>
                    )}
                  </div>
                  <h1 className="text-base font-semibold text-white leading-snug">
                    {detail.session.title}
                  </h1>
                  {detail.session.workspace_path && (
                    <div className="text-[11px] font-mono text-slate-500 truncate">
                      {detail.session.workspace_path}
                    </div>
                  )}
                </div>

                <button
                  onClick={() => setShowHandoff(true)}
                  className="shrink-0 inline-flex items-center gap-2 rounded-xl bg-indigo-500 px-4 py-2 text-xs font-semibold text-white shadow-lg shadow-indigo-500/20 hover:bg-indigo-400 transition"
                >
                  <Sparkles className="h-3.5 w-3.5" />
                  Smart Handoff
                </button>
              </div>

              {/* Sub-tabs */}
              <div className="mt-4 flex items-center justify-between">
                <div className="flex items-center gap-1">
                  <button
                    onClick={() => setActiveTab("conversation")}
                    className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                      activeTab === "conversation"
                        ? "bg-slate-800 text-white"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    <MessageSquare className="h-3.5 w-3.5" />
                    Conversation ({visibleEvents.length})
                  </button>
                  <button
                    onClick={() => setActiveTab("artifacts")}
                    className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                      activeTab === "artifacts"
                        ? "bg-slate-800 text-white"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    <FileText className="h-3.5 w-3.5" />
                    Artifacts ({detail.artifacts.length})
                  </button>
                </div>

                {activeTab === "conversation" && (
                  <label className="flex items-center gap-1.5 text-[11px] text-slate-400 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={showToolOutputs}
                      onChange={(e) => setShowToolOutputs(e.target.checked)}
                      className="rounded border-slate-700 bg-slate-800 accent-indigo-500"
                    />
                    Show raw tool outputs
                  </label>
                )}
              </div>
            </header>

            {/* Body */}
            <div className="flex-1 overflow-y-auto p-6">
              {loadingDetail ? (
                <div className="text-xs text-slate-500">Loading events...</div>
              ) : activeTab === "conversation" ? (
                <div className="space-y-4 max-w-4xl">
                  {visibleEvents.length === 0 ? (
                    <div className="text-xs text-slate-500">
                      No conversation events available in this session file.
                    </div>
                  ) : (
                    visibleEvents.map((ev) => (
                      <EventCard key={ev.seq} event={ev} />
                    ))
                  )}
                </div>
              ) : (
                <div className="space-y-4 max-w-4xl">
                  {detail.artifacts.length === 0 ? (
                    <div className="text-xs text-slate-500">
                      No Markdown artifacts detected for this session.
                    </div>
                  ) : (
                    detail.artifacts.map((art) => (
                      <div
                        key={art.path}
                        className="rounded-xl border border-slate-800 bg-slate-900/60 p-4 space-y-2"
                      >
                        <div className="flex items-center justify-between">
                          <div className="text-sm font-semibold text-white">
                            {art.name}
                          </div>
                          <span className="text-[11px] font-mono text-slate-500 truncate max-w-md">
                            {art.path}
                          </span>
                        </div>
                        {art.summary && (
                          <p className="text-xs text-indigo-300">{art.summary}</p>
                        )}
                        {art.content_preview && (
                          <pre className="mt-2 max-h-80 overflow-auto rounded-lg bg-slate-950 p-3 text-xs font-mono text-slate-300 whitespace-pre-wrap">
                            {art.content_preview}
                          </pre>
                        )}
                      </div>
                    ))
                  )}
                </div>
              )}
            </div>
          </>
        )}
      </main>

      {showHandoff && detail && (
        <HandoffModal
          session={detail.session}
          onClose={() => setShowHandoff(false)}
          onOpenSettings={() => setShowSettings(true)}
        />
      )}

      {showQuickPalette && (
        <QuickHandoffPalette
          sessions={sessions}
          onClose={() => setShowQuickPalette(false)}
          onOpenStudio={(s) => {
            setSelectedId(s.id);
            setShowHandoff(true);
          }}
        />
      )}

      {showConfigHub && (
        <ConfigHubModal
          workspaces={workspaces}
          initialWorkspace={
            workspaceFilter ?? detail?.session.workspace_path ?? null
          }
          onClose={() => setShowConfigHub(false)}
        />
      )}

      {showSettings && (
        <SettingsModal onClose={() => setShowSettings(false)} />
      )}
    </div>
  );
}

function EventCard({ event }: { event: Event }) {
  if (event.role === "user") {
    return (
      <div className="rounded-xl border border-indigo-500/20 bg-indigo-500/10 p-4">
        <div className="mb-1.5 text-[11px] font-semibold uppercase tracking-wider text-indigo-300">
          User
        </div>
        <div className="text-xs leading-relaxed text-slate-100 whitespace-pre-wrap break-words">
          {event.content}
        </div>
      </div>
    );
  }

  if (event.role === "assistant") {
    return (
      <div className="rounded-xl border border-slate-800 bg-slate-900/70 p-4">
        <div className="mb-1.5 text-[11px] font-semibold uppercase tracking-wider text-emerald-300">
          Assistant
        </div>
        <div className="text-xs leading-relaxed text-slate-200 whitespace-pre-wrap break-words">
          {event.content}
        </div>
      </div>
    );
  }

  if (event.role === "tool") {
    return (
      <div
        className={`rounded-lg border px-3.5 py-2.5 text-xs ${
          event.is_error
            ? "border-rose-500/30 bg-rose-500/10 text-rose-200"
            : "border-slate-800/80 bg-slate-900/40 text-slate-400"
        }`}
      >
        <div className="flex items-center gap-2 font-mono text-[11px]">
          {event.is_error ? (
            <AlertCircle className="h-3.5 w-3.5 text-rose-400 shrink-0" />
          ) : event.tool_kind?.kind === "run_command" ? (
            <Terminal className="h-3.5 w-3.5 text-amber-400 shrink-0" />
          ) : (
            <Wrench className="h-3.5 w-3.5 text-slate-500 shrink-0" />
          )}
          <span className="font-semibold text-slate-300">
            {event.tool_name || "tool"}
          </span>
          {event.tool_kind && (
            <span className="rounded bg-slate-800 px-1.5 py-0.5 text-[10px] text-slate-400">
              {event.tool_kind.kind}
            </span>
          )}
        </div>
        {event.tool_input && (
          <pre className="mt-1.5 overflow-x-auto text-[11px] font-mono text-slate-400 whitespace-pre-wrap break-all">
            {event.tool_input}
          </pre>
        )}
        {event.tool_name === "tool_output" && (
          <pre className="mt-1.5 max-h-48 overflow-auto text-[11px] font-mono whitespace-pre-wrap break-all">
            {event.content}
          </pre>
        )}
      </div>
    );
  }

  return (
    <div className="rounded-lg border border-slate-800 bg-slate-900/30 px-3.5 py-2 text-[11px] text-slate-400">
      {event.content}
    </div>
  );
}

export default App;

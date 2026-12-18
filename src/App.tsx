import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Blocks,
  RefreshCw,
  Search,
  Settings,
  X,
} from "lucide-react";
import { api } from "./lib/api";
import { applyThemeMode, loadThemeMode, type ThemeMode } from "./lib/theme";
import {
  createTranslator,
  detectInitialLocale,
  I18nContext,
  persistLocale,
  type Locale,
} from "./i18n";
import { IdeBrandIcon } from "./components/BrandIcons";
import {
  basename,
  formatRelativeTimeLocalized,
  SCRATCHPAD_WORKSPACE_ID,
} from "./components/ToolBadge";
import { SessionPreview, type PreviewTab } from "./components/SessionPreview";
import { ConfigHubView } from "./components/ConfigHubView";
import { SettingsView } from "./components/SettingsView";
import type {
  HandoffTarget,
  SearchHit,
  Session,
  SessionDetail,
  SourceTool,
  SyncSummary,
  WorkspaceSummary,
} from "./types/ucf";
import "./App.css";

type ActiveScreen = "sessions" | "config" | "settings";

const QUICK_LAUNCH_TARGETS: {
  id: HandoffTarget;
  tool: SourceTool;
  label: string;
  keyHint: string;
}[] = [
  { id: "claude_code", tool: "claude_code", label: "Claude", keyHint: "⌘1" },
  { id: "codex", tool: "codex", label: "Codex", keyHint: "⌘2" },
  { id: "antigravity", tool: "antigravity", label: "Antigravity", keyHint: "⌘3" },
];

function App() {
  const [locale, setLocaleState] = useState<Locale>(() => detectInitialLocale());
  const [theme, setThemeState] = useState<ThemeMode>(() => loadThemeMode());

  const setLocale = useCallback((next: Locale) => {
    setLocaleState(next);
    persistLocale(next);
  }, []);

  const setTheme = useCallback((next: ThemeMode) => {
    setThemeState(next);
    applyThemeMode(next);
  }, []);

  useEffect(() => {
    persistLocale(locale);
    applyThemeMode(theme);
  }, [locale, theme]);

  const t = useMemo(() => createTranslator(locale), [locale]);

  const [screen, setScreen] = useState<ActiveScreen>("sessions");
  const [previewTab, setPreviewTab] = useState<PreviewTab>("brief");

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
  const [launchingTarget, setLaunchingTarget] = useState<HandoffTarget | null>(null);
  const [toast, setToast] = useState<{ kind: "ok" | "err"; text: string } | null>(null);

  const searchInputRef = useRef<HTMLInputElement>(null);
  const rowRefs = useRef<Map<string, HTMLButtonElement>>(new Map());

  const showToast = useCallback((kind: "ok" | "err", text: string) => {
    setToast({ kind, text });
    window.setTimeout(() => {
      setToast((cur) => (cur?.text === text ? null : cur));
    }, 4500);
  }, []);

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
      showToast("err", String(e));
    }
  }, [toolFilter, workspaceFilter, showToast]);

  const handleSync = useCallback(async () => {
    setSyncing(true);
    try {
      const summary = await api.syncSessions();
      setSyncSummary(summary);
      await loadListAndWorkspaces();
    } catch (e) {
      showToast("err", String(e));
    } finally {
      setSyncing(false);
    }
  }, [loadListAndWorkspaces, showToast]);

  // Fast initial render from local SQLite + background sync
  useEffect(() => {
    loadListAndWorkspaces();
    handleSync();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    loadListAndWorkspaces();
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
        showToast("err", String(e));
      }
    }, 150);
    return () => clearTimeout(timer);
  }, [searchQuery, toolFilter, showToast]);

  // Load detail for selected session
  useEffect(() => {
    if (!selectedId) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setLoadingDetail(true);
    api
      .getSessionDetail(selectedId, 300)
      .then((d) => {
        if (!cancelled) setDetail(d);
      })
      .catch((e) => {
        if (!cancelled) showToast("err", String(e));
      })
      .finally(() => {
        if (!cancelled) setLoadingDetail(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedId, showToast]);

  const displayedItems = useMemo(() => {
    if (searchHits !== null) {
      return searchHits.map((h) => ({ session: h.session, snippet: h.snippet }));
    }
    return sessions.map((s) => ({ session: s, snippet: null as string | null }));
  }, [searchHits, sessions]);

  const activeSession = useMemo(
    () => displayedItems.find((x) => x.session.id === selectedId)?.session ?? null,
    [displayedItems, selectedId]
  );

  // Instant one-keystroke Handoff & Launch (Raycast style)
  const handleInstantLaunch = useCallback(
    async (target: HandoffTarget) => {
      if (!activeSession || launchingTarget) return;
      setLaunchingTarget(target);
      try {
        const pkg = await api.generateHandoff(activeSession.id, {
          target,
          include_git_snapshot: true,
          include_artifacts: true,
          max_recent_turns: 12,
          custom_next_step: null,
          use_llm: false,
        });
        const res = await api.launchHandoffTarget({
          target,
          workspacePath: activeSession.workspace_path,
          title: activeSession.title,
          markdown: pkg.markdown,
        });
        showToast("ok", res.message);
      } catch (e) {
        showToast("err", String(e));
      } finally {
        setLaunchingTarget(null);
      }
    },
    [activeSession, launchingTarget, showToast]
  );

  // Listen to backend watcher & Cmd+Shift+H global shortcut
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
      setScreen("sessions");
      setPreviewTab("brief");
      setTimeout(() => {
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }, 30);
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

  // Keyboard-first Raycast navigation
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const targetEl = e.target as HTMLElement | null;
      const inTextarea = targetEl?.tagName === "TEXTAREA";
      const inTextInput =
        targetEl?.tagName === "INPUT" && targetEl !== searchInputRef.current;

      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setScreen("sessions");
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
        return;
      }

      if (e.key === "Escape") {
        if (screen !== "sessions") {
          setScreen("sessions");
          return;
        }
        if (previewTab === "handoff") {
          setPreviewTab("brief");
          return;
        }
        if (searchQuery) {
          setSearchQuery("");
          return;
        }
      }

      if (screen !== "sessions" || inTextarea || inTextInput) return;

      // Cmd+1 / Cmd+2 / Cmd+3 -> Instant handoff launch
      if (e.metaKey || e.ctrlKey) {
        if (e.key === "1") {
          e.preventDefault();
          handleInstantLaunch("claude_code");
          return;
        }
        if (e.key === "2") {
          e.preventDefault();
          handleInstantLaunch("codex");
          return;
        }
        if (e.key === "3") {
          e.preventDefault();
          handleInstantLaunch("antigravity");
          return;
        }
      }

      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        if (displayedItems.length === 0) return;
        e.preventDefault();
        const curIdx = displayedItems.findIndex(
          (x) => x.session.id === selectedId
        );
        const delta = e.key === "ArrowDown" ? 1 : -1;
        const nextIdx =
          curIdx < 0
            ? 0
            : (curIdx + delta + displayedItems.length) % displayedItems.length;
        const nextId = displayedItems[nextIdx].session.id;
        setSelectedId(nextId);
        rowRefs.current
          .get(nextId)
          ?.scrollIntoView({ block: "nearest", behavior: "smooth" });
        return;
      }

      if (e.key === "Tab" && !e.shiftKey) {
        e.preventDefault();
        setPreviewTab((prev) => (prev === "handoff" ? "brief" : "handoff"));
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    displayedItems,
    selectedId,
    screen,
    previewTab,
    searchQuery,
    handleInstantLaunch,
  ]);

  const i18nValue = useMemo(
    () => ({ locale, setLocale, t }),
    [locale, setLocale, t]
  );

  return (
    <I18nContext.Provider value={i18nValue}>
      <div className="flex h-screen w-screen flex-col overflow-hidden bg-[var(--bg)] text-[var(--label)] select-none">
        {/* Unified macOS Overlay Command Bar (52px) */}
        <header
          data-tauri-drag-region
          className="flex h-[52px] shrink-0 items-center gap-2.5 border-b border-[var(--separator)] bg-[var(--glass-bg)] backdrop-blur-xl pl-[78px] pr-3.5"
        >
          {/* Raycast-style borderless unified search */}
          <div className="relative flex flex-1 items-center min-w-0">
            <Search className="pointer-events-none h-4 w-4 shrink-0 text-[var(--label-3)]" />
            <input
              ref={searchInputRef}
              autoFocus
              type="text"
              value={searchQuery}
              onFocus={() => screen !== "sessions" && setScreen("sessions")}
              onChange={(e) => {
                if (screen !== "sessions") setScreen("sessions");
                setSearchQuery(e.target.value);
              }}
              placeholder={t("searchPlaceholder")}
              className="w-full bg-transparent pl-2.5 pr-7 py-1.5 text-[14px] text-[var(--label)] placeholder:text-[var(--placeholder)] focus:outline-none"
            />
            {searchQuery && (
              <button
                onClick={() => setSearchQuery("")}
                className="absolute right-1 rounded p-0.5 text-[var(--label-3)] hover:text-[var(--label)]"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>

          {/* Authentic IDE Source Segmented Filter */}
          <div className="inline-flex shrink-0 items-center rounded-[8px] bg-[var(--fill-2)] p-0.5">
            <button
              onClick={() => {
                setScreen("sessions");
                setToolFilter(null);
              }}
              className={`rounded-[6px] px-2 py-1 text-[11.5px] font-medium transition ${
                toolFilter === null && screen === "sessions"
                  ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                  : "text-[var(--label-2)] hover:text-[var(--label)]"
              }`}
            >
              {t("allSources")}
            </button>
            {(["claude_code", "codex", "antigravity"] as SourceTool[]).map(
              (tool) => {
                const active = toolFilter === tool && screen === "sessions";
                return (
                  <button
                    key={tool}
                    onClick={() => {
                      setScreen("sessions");
                      setToolFilter(active ? null : tool);
                    }}
                    title={
                      tool === "claude_code"
                        ? "Claude Code"
                        : tool === "codex"
                          ? "OpenAI Codex"
                          : "Google Antigravity"
                    }
                    className={`inline-flex items-center justify-center rounded-[6px] px-2 py-1 transition ${
                      active
                        ? "bg-[var(--bg-elevated)] shadow-xs"
                        : "opacity-65 hover:opacity-100"
                    }`}
                  >
                    <IdeBrandIcon tool={tool} size={14} />
                  </button>
                );
              }
            )}
          </div>

          {/* Compact Workspace Picker */}
          <select
            value={workspaceFilter ?? ""}
            onChange={(e) => {
              setScreen("sessions");
              setWorkspaceFilter(e.target.value || null);
            }}
            className="max-w-[148px] shrink-0 truncate rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2 py-1 text-[11.5px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
          >
            <option value="">{t("allWorkspaces")}</option>
            {workspaces.map((ws) => (
              <option key={ws.workspace_path} value={ws.workspace_path}>
                {ws.workspace_path === SCRATCHPAD_WORKSPACE_ID
                  ? `${t("scratchpad")} (${ws.session_count})`
                  : `${basename(ws.workspace_path)} (${ws.session_count})`}
              </option>
            ))}
          </select>

          {/* Quiet utility buttons */}
          <div className="flex shrink-0 items-center gap-1 border-l border-[var(--separator)] pl-2">
            <button
              onClick={() =>
                setScreen((s) => (s === "config" ? "sessions" : "config"))
              }
              title={t("configHub")}
              className={`rounded-[7px] p-1.5 transition ${
                screen === "config"
                  ? "bg-[var(--bg-selected)] text-[var(--accent-text)]"
                  : "text-[var(--label-2)] hover:bg-[var(--bg-hover)] hover:text-[var(--label)]"
              }`}
            >
              <Blocks className="h-3.5 w-3.5" />
            </button>
            <button
              onClick={() =>
                setScreen((s) => (s === "settings" ? "sessions" : "settings"))
              }
              title={t("settings")}
              className={`rounded-[7px] p-1.5 transition ${
                screen === "settings"
                  ? "bg-[var(--bg-selected)] text-[var(--accent-text)]"
                  : "text-[var(--label-2)] hover:bg-[var(--bg-hover)] hover:text-[var(--label)]"
              }`}
            >
              <Settings className="h-3.5 w-3.5" />
            </button>
            <button
              onClick={handleSync}
              disabled={syncing}
              title={t("syncNow")}
              className="rounded-[7px] p-1.5 text-[var(--label-2)] hover:bg-[var(--bg-hover)] hover:text-[var(--label)] disabled:opacity-40"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${syncing ? "animate-spin" : ""}`}
              />
            </button>
            <button
              onClick={() => setLocale(locale === "zh-Hans" ? "en" : "zh-Hans")}
              className="rounded-[7px] px-1.5 py-1 text-[11px] font-medium text-[var(--label-2)] hover:bg-[var(--bg-hover)] hover:text-[var(--label)]"
            >
              {t("languageToggle")}
            </button>
          </div>
        </header>

        {/* Main Canvas: Zero Modal Overlays */}
        {screen === "config" ? (
          <ConfigHubView
            workspaces={workspaces}
            initialWorkspace={
              workspaceFilter ?? detail?.session.workspace_path ?? null
            }
            onBack={() => setScreen("sessions")}
          />
        ) : screen === "settings" ? (
          <SettingsView
            theme={theme}
            onThemeChange={setTheme}
            onBack={() => setScreen("sessions")}
          />
        ) : (
          <div className="flex flex-1 overflow-hidden">
            {/* Left Command List (340px) */}
            <aside className="flex w-[340px] shrink-0 flex-col border-r border-[var(--separator)] bg-[var(--bg-2)]/55">
              <div className="flex-1 overflow-y-auto px-2 py-2 space-y-0.5">
                {displayedItems.length === 0 ? (
                  <div className="px-4 py-10 text-center text-[12.5px] text-[var(--label-3)]">
                    {syncing ? t("scanningSessions") : t("emptySessions")}
                  </div>
                ) : (
                  displayedItems.map(({ session, snippet }) => {
                    const selected = session.id === selectedId;
                    return (
                      <button
                        key={session.id}
                        ref={(el) => {
                          if (el) rowRefs.current.set(session.id, el);
                          else rowRefs.current.delete(session.id);
                        }}
                        onClick={() => {
                          setSelectedId(session.id);
                          if (previewTab === "handoff") setPreviewTab("brief");
                        }}
                        className={`flex w-full items-start gap-2.5 rounded-[9px] px-2.5 py-2 text-left transition ${
                          selected
                            ? "bg-[var(--bg-selected)]"
                            : "hover:bg-[var(--bg-hover)]"
                        }`}
                      >
                        <div className="mt-0.5 shrink-0">
                          <IdeBrandIcon tool={session.source_tool} size={15} />
                        </div>
                        <div className="min-w-0 flex-1">
                          <div className="flex items-baseline justify-between gap-2">
                            <span
                              className={`truncate text-[13px] font-medium ${
                                selected
                                  ? "text-[var(--label)]"
                                  : "text-[var(--label)]"
                              }`}
                            >
                              {session.title}
                            </span>
                            <span className="shrink-0 text-[10.5px] text-[var(--label-3)]">
                              {formatRelativeTimeLocalized(session.updated_at, t)}
                            </span>
                          </div>

                          {snippet ? (
                            <div
                              className="cb-snippet mt-0.5 text-[11.5px] text-[var(--label-2)] line-clamp-2"
                              dangerouslySetInnerHTML={{ __html: snippet }}
                            />
                          ) : (
                            <div className="mt-0.5 flex items-center gap-1.5 text-[11.5px] text-[var(--label-2)] truncate">
                              <span className="truncate">
                                {basename(
                                  session.workspace_path,
                                  t("scratchpad"),
                                  t("noWorkspace")
                                )}
                              </span>
                              {session.git_branch && (
                                <span className="truncate text-[var(--label-3)]">
                                  · {session.git_branch}
                                </span>
                              )}
                            </div>
                          )}
                        </div>
                      </button>
                    );
                  })
                )}
              </div>
            </aside>

            {/* Right Intelligence Card / Transcript / Handoff Canvas */}
            <SessionPreview
              detail={detail}
              loading={loadingDetail}
              activeTab={previewTab}
              onTabChange={setPreviewTab}
              onOpenSettings={() => setScreen("settings")}
            />
          </div>
        )}

        {/* Bottom Raycast-style Persistent Action Bar (44px) */}
        <footer className="flex h-[44px] shrink-0 items-center justify-between gap-3 border-t border-[var(--separator)] bg-[var(--glass-bg)] backdrop-blur-xl px-4 text-[11.5px]">
          <div className="flex items-center gap-3 min-w-0">
            <span className="inline-flex items-center gap-1.5 text-[var(--label-2)] shrink-0">
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  syncing ? "bg-[var(--orange)]" : "bg-[var(--green)]"
                }`}
              />
              {syncing
                ? t("indexing")
                : syncSummary
                  ? `${t("liveStatus")} · ${t("sessionsCount", {
                      n: syncSummary.total_sessions,
                    })}`
                  : t("liveStatus")}
            </span>

            {toast ? (
              <span
                className={`truncate font-medium ${
                  toast.kind === "err"
                    ? "text-[var(--red)]"
                    : "text-[var(--green)]"
                }`}
              >
                {toast.text}
              </span>
            ) : (
              screen === "sessions" && (
                <div className="hidden md:flex items-center gap-2.5 text-[var(--label-3)]">
                  <span className="inline-flex items-center gap-1">
                    <kbd className="mac-kbd">↑</kbd>
                    <kbd className="mac-kbd">↓</kbd>
                    {t("shortcutNavigate")}
                  </span>
                  <span className="inline-flex items-center gap-1">
                    <kbd className="mac-kbd">Tab</kbd>
                    {t("shortcutHandoff")}
                  </span>
                </div>
              )
            )}
          </div>

          {screen === "sessions" && activeSession && (
            <div className="flex shrink-0 items-center gap-1.5">
              <span className="text-[var(--label-3)] mr-0.5 hidden sm:inline">
                {t("handoffTo")}
              </span>
              {QUICK_LAUNCH_TARGETS.map((item) => (
                <button
                  key={item.id}
                  disabled={launchingTarget !== null}
                  onClick={() => handleInstantLaunch(item.id)}
                  className="inline-flex items-center gap-1.5 rounded-[7px] border border-[var(--separator)] bg-[var(--bg-elevated)] px-2.5 py-1 text-[11.5px] font-medium text-[var(--label)] hover:border-[var(--accent)] transition disabled:opacity-45"
                >
                  <IdeBrandIcon tool={item.tool} size={13} />
                  <span>
                    {launchingTarget === item.id ? "…" : item.label}
                  </span>
                  <kbd className="mac-kbd ml-0.5">{item.keyHint}</kbd>
                </button>
              ))}
            </div>
          )}
        </footer>
      </div>
    </I18nContext.Provider>
  );
}

export default App;

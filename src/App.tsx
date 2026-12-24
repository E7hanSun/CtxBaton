import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { RefreshCw } from "lucide-react";
import { api } from "./lib/api";
import { isMacOS } from "./lib/platform";
import { applyThemeMode, loadThemeMode, type ThemeMode } from "./lib/theme";
import {
  createTranslator,
  detectInitialLocale,
  I18nContext,
  persistLocale,
  type Locale,
} from "./i18n";
import { RelayFlowView } from "./components/RelayFlowView";
import { HistorySearchView } from "./components/HistorySearchView";
import { ConfigHubView } from "./components/ConfigHubView";
import { SettingsView } from "./components/SettingsView";
import type {
  DetectedIde,
  Session,
  SourceTool,
  SyncSummary,
  WorkspaceSummary,
} from "./types/ucf";
import "./App.css";

type NavPage = "relay" | "history" | "config" | "settings";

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

  const [page, setPage] = useState<NavPage>("relay");
  const [updateCheckTick, setUpdateCheckTick] = useState(0);
  const [syncing, setSyncing] = useState(false);
  const [syncSummary, setSyncSummary] = useState<SyncSummary | null>(null);
  const [workspaces, setWorkspaces] = useState<WorkspaceSummary[]>([]);
  const [sessions, setSessions] = useState<Session[]>([]);
  const [detectedIdes, setDetectedIdes] = useState<DetectedIde[]>([]);
  // The selection is a whole session, not an id to look up in `sessions`:
  // `sessions` is only the newest page of the index, while search and the
  // History filters can select a session outside it. Once set it changes only
  // when the user picks another session, disables its tool, or the session is
  // deleted at the source.
  const [selected, setSelected] = useState<Session | null>(null);
  const selectedId = selected?.id ?? null;

  const loadDetectedIdes = useCallback(async () => {
    try {
      const list = await api.detectIdes();
      setDetectedIdes(list);
    } catch {
      // ignore transient errors
    }
  }, []);

  const loadData = useCallback(async () => {
    try {
      const [ws, list, ides] = await Promise.all([
        api.listWorkspaces(),
        api.listSessions({
          includeArchived: true,
          includeSubagents: false,
          limit: 300,
        }),
        api.detectIdes(),
      ]);
      setWorkspaces(ws);
      setSessions(list);
      setDetectedIdes(ides);
      setSelected((prev) => prev && (list.find((s) => s.id === prev.id) ?? prev));
    } catch {
      // ignore transient errors
    }
  }, []);

  const handleSync = useCallback(async () => {
    setSyncing(true);
    try {
      const summary = await api.syncSessions();
      setSyncSummary(summary);
      await loadData();
    } finally {
      setSyncing(false);
    }
  }, [loadData]);

  useEffect(() => {
    loadData();
    handleSync();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A selection missing from the loaded page is either outside it or deleted
  // at the source; only the index can tell. A deleted one is dropped.
  useEffect(() => {
    if (!selectedId || sessions.some((s) => s.id === selectedId)) return;
    let cancelled = false;
    api
      .getSession(selectedId)
      .then((fresh) => {
        if (cancelled) return;
        setSelected((cur) => (cur?.id === selectedId ? fresh : cur));
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [sessions, selectedId]);

  // Live watcher, Cmd+Shift+H shortcut & tray update check listener
  useEffect(() => {
    let unlistenSync: (() => void) | null = null;
    let unlistenQuick: (() => void) | null = null;
    let unlistenUpdate: (() => void) | null = null;

    listen<SyncSummary>("ctxbaton://sessions-updated", (event) => {
      setSyncSummary(event.payload);
      loadData();
    })
      .then((fn) => {
        unlistenSync = fn;
      })
      .catch(() => {});

    listen("ctxbaton://quick-handoff", () => {
      setPage("relay");
    })
      .then((fn) => {
        unlistenQuick = fn;
      })
      .catch(() => {});

    listen("ctxbaton://check-updates", () => {
      setPage("settings");
      setUpdateCheckTick((n) => n + 1);
    })
      .then((fn) => {
        unlistenUpdate = fn;
      })
      .catch(() => {});

    return () => {
      unlistenSync?.();
      unlistenQuick?.();
      unlistenUpdate?.();
    };
  }, [loadData]);

  // Simple Escape back to main relay page from settings/config
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPage("history");
      } else if (e.key === "Escape" && (page === "settings" || page === "config")) {
        setPage("relay");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [page]);

  const activeTools: SourceTool[] = useMemo(() => {
    if (detectedIdes.length === 0) {
      return ["antigravity", "codex", "claude_code"];
    }
    const enabled = detectedIdes.filter((d) => d.enabled).map((d) => d.tool);
    return enabled.length > 0 ? enabled : detectedIdes.map((d) => d.tool);
  }, [detectedIdes]);

  const visibleSessions = useMemo(
    () => sessions.filter((s) => activeTools.includes(s.source_tool)),
    [sessions, activeTools]
  );

  // Disabling a tool drops a selection that belongs to it.
  const activeToolsKey = activeTools.join(",");
  useEffect(() => {
    setSelected((cur) =>
      cur && !activeTools.includes(cur.source_tool) ? null : cur
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeToolsKey]);

  // With nothing selected, start on the newest visible session.
  useEffect(() => {
    if (!selected && visibleSessions[0]) setSelected(visibleSessions[0]);
  }, [selected, visibleSessions]);

  const i18nValue = useMemo(
    () => ({ locale, setLocale, t }),
    [locale, setLocale, t]
  );

  const navItems: { id: NavPage; label: string }[] = [
    { id: "relay", label: t("navRelay") },
    { id: "history", label: t("navHistory") },
    { id: "config", label: t("navConfig") },
  ];

  return (
    <I18nContext.Provider value={i18nValue}>
      <div className="flex h-screen w-screen flex-col overflow-hidden bg-[var(--bg)] text-[var(--label)] select-none">
        {/* Clean Navigation Bar (52px) — macOS traffic-light padding on macOS only */}
        <header
          data-tauri-drag-region
          className={`flex h-[52px] shrink-0 items-center justify-between gap-4 border-b border-[var(--separator)] bg-[var(--glass-bg)] backdrop-blur-xl ${
            isMacOS() ? "pl-[80px]" : "pl-4"
          } pr-4`}
        >
          <div className="inline-flex items-center rounded-[9px] bg-[var(--fill-2)] p-0.5 text-[12.5px] font-medium">
            {navItems.map((item) => {
              const active = page === item.id;
              return (
                <button
                  key={item.id}
                  onClick={() => setPage(item.id)}
                  className={`rounded-[7px] px-3.5 py-1 transition ${
                    active
                      ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                      : "text-[var(--label-2)] hover:text-[var(--label)]"
                  }`}
                >
                  {item.label}
                </button>
              );
            })}
          </div>

          <div data-tauri-drag-region className="flex-1 h-full min-w-[24px]" />

          <div className="flex items-center gap-2 text-[12px]">
            {syncSummary && (
              <span className="hidden sm:inline text-[11.5px] text-[var(--label-3)] mr-1">
                {t("sessionsCount", { n: syncSummary.total_sessions })}
              </span>
            )}
            <button
              onClick={handleSync}
              disabled={syncing}
              className="inline-flex items-center gap-1.5 rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1 text-[var(--label-2)] hover:text-[var(--label)] disabled:opacity-45"
            >
              <RefreshCw
                className={`h-3 w-3 ${syncing ? "animate-spin" : ""}`}
              />
              {t("syncNow")}
            </button>
            <button
              onClick={() =>
                setPage((p) => (p === "settings" ? "relay" : "settings"))
              }
              className={`rounded-[7px] border px-2.5 py-1 transition ${
                page === "settings"
                  ? "border-[var(--accent)] bg-[var(--bg-selected)] text-[var(--accent-text)] font-medium"
                  : "border-[var(--separator)] bg-[var(--bg)] text-[var(--label-2)] hover:text-[var(--label)]"
              }`}
            >
              {t("settings")}
            </button>
            <button
              onClick={() => setLocale(locale === "zh-Hans" ? "en" : "zh-Hans")}
              className="rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2 py-1 text-[11.5px] font-medium text-[var(--label-2)] hover:text-[var(--label)]"
            >
              {t("languageToggle")}
            </button>
          </div>
        </header>

        {/* Main Workspace */}
        {page === "relay" && (
          <RelayFlowView
            sessions={visibleSessions}
            activeTools={activeTools}
            selectedSession={selected}
            onSelect={setSelected}
            syncing={syncing}
            onViewTranscript={(session) => {
              setSelected(session);
              setPage("history");
            }}
            onOpenSettings={() => setPage("settings")}
          />
        )}

        {page === "history" && (
          <HistorySearchView
            workspaces={workspaces}
            activeTools={activeTools}
            initialSessionId={selectedId}
            onSendToRelay={(session) => {
              setSelected(session);
              setPage("relay");
            }}
          />
        )}

        {page === "config" && (
          <ConfigHubView
            workspaces={workspaces}
            initialWorkspace={selected?.workspace_path ?? null}
            onBack={() => setPage("relay")}
          />
        )}

        {page === "settings" && (
          <SettingsView
            theme={theme}
            onThemeChange={setTheme}
            onBack={() => setPage("relay")}
            detectedIdes={detectedIdes}
            onIdesChanged={loadDetectedIdes}
            autoCheckUpdateTick={updateCheckTick}
          />
        )}
      </div>
    </I18nContext.Provider>
  );
}

export default App;

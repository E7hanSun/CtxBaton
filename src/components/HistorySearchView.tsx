import { useEffect, useMemo, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  AlertCircle,
  ArrowRight,
  ChevronDown,
  ChevronRight,
  GitBranch,
  Search,
  Wrench,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import { renderSnippet } from "../lib/snippet";
import { useI18n } from "../i18n";
import { IdeBrandIcon } from "./BrandIcons";
import {
  basename,
  formatRelativeTimeLocalized,
  formatTokens,
  SCRATCHPAD_WORKSPACE_ID,
} from "./ToolBadge";
import type {
  Event,
  SearchHit,
  Session,
  SessionDetail,
  SourceTool,
  WorkspaceSummary,
} from "../types/ucf";

interface HistorySearchViewProps {
  workspaces: WorkspaceSummary[];
  activeTools: SourceTool[];
  initialSessionId: string | null;
  onSendToRelay: (session: Session) => void;
}

type TimelineItem =
  | { kind: "message"; event: Event }
  | { kind: "tools"; id: number; events: Event[]; hasError: boolean };

function groupEvents(events: Event[], includeRawOutputs: boolean): TimelineItem[] {
  const filtered = includeRawOutputs
    ? events
    : events.filter((e) => e.role !== "tool" || e.tool_name !== "tool_output" || e.is_error);
  const out: TimelineItem[] = [];
  for (const ev of filtered) {
    if (ev.role === "tool") {
      const last = out[out.length - 1];
      if (last && last.kind === "tools") {
        last.events.push(ev);
        if (ev.is_error) last.hasError = true;
      } else {
        out.push({ kind: "tools", id: ev.seq, events: [ev], hasError: ev.is_error });
      }
    } else {
      out.push({ kind: "message", event: ev });
    }
  }
  return out;
}

export function HistorySearchView({
  workspaces,
  activeTools,
  initialSessionId,
  onSendToRelay,
}: HistorySearchViewProps) {
  const { t } = useI18n();
  const [query, setQuery] = useState("");
  const [toolFilter, setToolFilter] = useState<SourceTool | null>(null);
  const [workspaceFilter, setWorkspaceFilter] = useState<string | null>(null);
  const [sessions, setSessions] = useState<Session[]>([]);
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(initialSessionId);
  const [detail, setDetail] = useState<SessionDetail | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [tab, setTab] = useState<"transcript" | "artifacts">("transcript");
  const [showRawOutputs, setShowRawOutputs] = useState(false);

  useEffect(() => {
    if (initialSessionId) setSelectedId(initialSessionId);
  }, [initialSessionId]);

  useEffect(() => {
    let cancelled = false;
    // Unfiltered, the list is just the newest page of the index, so a selection
    // missing from it is still a real session (an older one, or a subagent run)
    // and stays. Under a filter the selection follows the filtered list.
    const unfiltered = toolFilter === null && workspaceFilter === null;
    api
      .listSessions({
        toolFilter,
        workspaceFilter,
        includeArchived: true,
        includeSubagents: false,
        limit: 300,
      })
      .then((list) => {
        if (cancelled) return;
        setSessions(list);
        setSelectedId((prev) =>
          prev && (unfiltered || list.some((s) => s.id === prev))
            ? prev
            : (list[0]?.id ?? null)
        );
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [toolFilter, workspaceFilter]);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits(null);
      return;
    }
    const timer = setTimeout(() => {
      api
        .searchSessions(q, toolFilter, 60)
        .then((res) => {
          setHits(res);
          if (res.length > 0) setSelectedId(res[0].session.id);
        })
        .catch(() => {});
    }, 150);
    return () => clearTimeout(timer);
  }, [query, toolFilter]);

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
      .catch(() => {})
      .finally(() => {
        if (!cancelled) setLoadingDetail(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedId]);

  const items = useMemo(() => {
    const raw = hits
      ? hits.map((h) => ({ session: h.session, snippet: h.snippet }))
      : sessions.map((s) => ({ session: s, snippet: null as string | null }));
    return raw.filter((item) => activeTools.includes(item.session.source_tool));
  }, [hits, sessions, activeTools]);

  const timeline = useMemo(
    () => (detail ? groupEvents(detail.events, showRawOutputs) : []),
    [detail, showRawOutputs]
  );

  return (
    <div className="flex flex-1 flex-col overflow-hidden bg-[var(--bg)]">
      {/* Search & Filter Strip */}
      <div className="flex flex-wrap items-center gap-2.5 border-b border-[var(--separator)] bg-[var(--bg-2)]/60 px-4 py-2.5">
        <div className="relative flex-1 min-w-[220px]">
          <Search className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-[var(--label-3)]" />
          <input
            autoFocus
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("searchPlaceholder")}
            className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] pl-8 pr-7 py-1.5 text-[12.5px] text-[var(--label)] placeholder:text-[var(--placeholder)] focus:border-[var(--accent)] focus:outline-none"
          />
          {query && (
            <button
              onClick={() => setQuery("")}
              className="absolute right-2 top-2 text-[var(--label-3)] hover:text-[var(--label)]"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        <div className="inline-flex items-center rounded-[8px] bg-[var(--fill-2)] p-0.5">
          <button
            onClick={() => setToolFilter(null)}
            className={`rounded-[6px] px-2.5 py-1 text-[11.5px] font-medium ${
              toolFilter === null
                ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                : "text-[var(--label-2)]"
            }`}
          >
            {t("allSources")}
          </button>
          {activeTools.map((tool) => (
            <button
              key={tool}
              onClick={() =>
                setToolFilter((cur) => (cur === tool ? null : tool))
              }
              className={`inline-flex items-center justify-center rounded-[6px] px-2 py-1 ${
                toolFilter === tool
                  ? "bg-[var(--bg-elevated)] shadow-xs"
                  : "opacity-65 hover:opacity-100"
              }`}
            >
              <IdeBrandIcon tool={tool} size={13} />
            </button>
          ))}
        </div>

        <select
          value={workspaceFilter ?? ""}
          onChange={(e) => setWorkspaceFilter(e.target.value || null)}
          className="max-w-[180px] truncate rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1.5 text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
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
      </div>

      {/* Master-Detail */}
      <div className="flex flex-1 overflow-hidden">
        <aside className="w-[330px] shrink-0 overflow-y-auto border-r border-[var(--separator)] bg-[var(--bg-2)]/40 p-2 space-y-0.5">
          {items.length === 0 ? (
            <div className="p-8 text-center text-[12px] text-[var(--label-3)]">
              {t("emptySessions")}
            </div>
          ) : (
            items.map(({ session, snippet }) => (
              <button
                key={session.id}
                onClick={() => setSelectedId(session.id)}
                className={`flex w-full items-start gap-2.5 rounded-[9px] px-2.5 py-2 text-left transition ${
                  session.id === selectedId
                    ? "bg-[var(--bg-selected)]"
                    : "hover:bg-[var(--bg-hover)]"
                }`}
              >
                <div className="mt-0.5 shrink-0">
                  <IdeBrandIcon tool={session.source_tool} size={14} />
                </div>
                <div className="min-w-0 flex-1">
                  <div className="flex items-baseline justify-between gap-2">
                    <span className="truncate text-[12.5px] font-medium text-[var(--label)]">
                      {session.title}
                    </span>
                    <span className="shrink-0 text-[10.5px] text-[var(--label-3)]">
                      {formatRelativeTimeLocalized(session.updated_at, t)}
                    </span>
                  </div>
                  {snippet ? (
                    <div className="cb-snippet mt-0.5 text-[11.5px] text-[var(--label-2)] line-clamp-2">
                      {renderSnippet(snippet)}
                    </div>
                  ) : (
                    <div className="mt-0.5 text-[11px] font-mono text-[var(--label-3)] truncate">
                      {basename(session.workspace_path, t("scratchpad"), t("noWorkspace"))}
                    </div>
                  )}
                </div>
              </button>
            ))
          )}
        </aside>

        <main className="flex flex-1 flex-col overflow-hidden select-text">
          {!detail ? (
            <div className="flex flex-1 items-center justify-center text-[13px] text-[var(--label-3)]">
              {loadingDetail ? t("loadingDetail") : t("emptySessions")}
            </div>
          ) : (
            <>
              <div className="border-b border-[var(--separator)] px-5 py-3.5 space-y-2.5">
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0 space-y-1">
                    <div className="flex items-center gap-2">
                      <IdeBrandIcon tool={detail.session.source_tool} size={15} />
                      <h2 className="text-[14.5px] font-semibold text-[var(--label)] truncate">
                        {detail.session.title}
                      </h2>
                    </div>
                    <div className="flex flex-wrap items-center gap-x-2.5 text-[11.5px] font-mono text-[var(--label-2)]">
                      {detail.session.workspace_path && (
                        <span className="truncate max-w-md">
                          {detail.session.workspace_path}
                        </span>
                      )}
                      {detail.session.git_branch && (
                        <span className="inline-flex items-center gap-1 text-[var(--label-3)]">
                          <GitBranch className="h-3 w-3" />
                          {detail.session.git_branch}
                        </span>
                      )}
                      {detail.session.token_estimate > 0 && (
                        <span className="text-[var(--label-3)]">
                          {formatTokens(detail.session.token_estimate)}
                        </span>
                      )}
                    </div>
                  </div>

                  <button
                    onClick={() => onSendToRelay(detail.session)}
                    className="shrink-0 inline-flex items-center gap-1.5 rounded-[8px] bg-[var(--accent-fill)] px-3.5 py-1.5 text-[12px] font-medium text-white hover:opacity-90"
                  >
                    {t("sendToRelay")}
                    <ArrowRight className="h-3.5 w-3.5" />
                  </button>
                </div>

                <div className="flex items-center justify-between">
                  <div className="inline-flex rounded-[8px] bg-[var(--fill-2)] p-0.5 text-[12px]">
                    <button
                      onClick={() => setTab("transcript")}
                      className={`rounded-[6px] px-2.5 py-1 font-medium ${
                        tab === "transcript"
                          ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                          : "text-[var(--label-2)]"
                      }`}
                    >
                      {t("transcriptTab")}
                    </button>
                    <button
                      onClick={() => setTab("artifacts")}
                      className={`rounded-[6px] px-2.5 py-1 font-medium ${
                        tab === "artifacts"
                          ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                          : "text-[var(--label-2)]"
                      }`}
                    >
                      {t("artifactsTab")} ({detail.artifacts.length})
                    </button>
                  </div>

                  {tab === "transcript" && (
                    <label className="flex items-center gap-1.5 text-[11.5px] text-[var(--label-2)] cursor-pointer select-none">
                      <input
                        type="checkbox"
                        checked={showRawOutputs}
                        onChange={(e) => setShowRawOutputs(e.target.checked)}
                        className="accent-[var(--accent)]"
                      />
                      {t("showToolOutputs")}
                    </label>
                  )}
                </div>
              </div>

              <div className="flex-1 overflow-y-auto px-5 py-4 space-y-3">
                {tab === "transcript" ? (
                  timeline.length === 0 ? (
                    <div className="text-[12.5px] text-[var(--label-3)]">
                      {t("noEvents")}
                    </div>
                  ) : (
                    timeline.map((item) =>
                      item.kind === "message" ? (
                        <div
                          key={item.event.seq}
                          className={`rounded-[10px] border px-3.5 py-3 ${
                            item.event.role === "user"
                              ? "border-[var(--separator)] bg-[var(--bg-2)]"
                              : "border-transparent px-1"
                          }`}
                        >
                          <div className="mb-1 text-[11px] font-semibold text-[var(--label-2)]">
                            {item.event.role === "user"
                              ? t("userRole")
                              : item.event.role === "assistant"
                                ? t("assistantRole")
                                : "System"}
                          </div>
                          <div className="cb-prose">
                            <ReactMarkdown remarkPlugins={[remarkGfm]}>
                              {item.event.content}
                            </ReactMarkdown>
                          </div>
                        </div>
                      ) : (
                        <ToolGroupRow
                          key={`tg-${item.id}`}
                          events={item.events}
                          hasError={item.hasError}
                        />
                      )
                    )
                  )
                ) : detail.artifacts.length === 0 ? (
                  <div className="text-[12.5px] text-[var(--label-3)]">
                    {t("noArtifacts")}
                  </div>
                ) : (
                  detail.artifacts.map((art) => (
                    <div
                      key={art.path}
                      className="rounded-[12px] border border-[var(--separator)] bg-[var(--bg-2)] p-4 space-y-2"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-semibold text-[13px] text-[var(--label)]">
                          {art.name}
                        </span>
                        <span className="font-mono text-[11px] text-[var(--label-3)] truncate max-w-xs">
                          {art.path}
                        </span>
                      </div>
                      {art.content_preview && (
                        <div className="rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] p-3 max-h-80 overflow-y-auto cb-prose">
                          <ReactMarkdown remarkPlugins={[remarkGfm]}>
                            {art.content_preview}
                          </ReactMarkdown>
                        </div>
                      )}
                    </div>
                  ))
                )}
              </div>
            </>
          )}
        </main>
      </div>
    </div>
  );
}

function ToolGroupRow({ events, hasError }: { events: Event[]; hasError: boolean }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(hasError);

  return (
    <div className="rounded-[9px] border border-[var(--separator)] bg-[var(--bg-2)]/70">
      <button
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center justify-between px-3 py-1.5 text-[11.5px] text-[var(--label-2)] hover:text-[var(--label)]"
      >
        <span className="inline-flex items-center gap-1.5">
          {open ? (
            <ChevronDown className="h-3.5 w-3.5" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5" />
          )}
          {hasError ? (
            <AlertCircle className="h-3.5 w-3.5 text-[var(--red)]" />
          ) : (
            <Wrench className="h-3 w-3 text-[var(--label-3)]" />
          )}
          <span>{t("toolsCollapsedSummary", { n: events.length })}</span>
        </span>
      </button>
      {open && (
        <div className="border-t border-[var(--separator)] divide-y divide-[var(--separator)]">
          {events.map((ev) => (
            <div key={ev.seq} className="px-3 py-2 text-[11.5px] font-mono">
              <div className={ev.is_error ? "text-[var(--red)]" : "text-[var(--label)]"}>
                {ev.tool_name || "tool"}
              </div>
              {ev.tool_input && (
                <pre className="mt-1 text-[11px] text-[var(--label-2)] whitespace-pre-wrap break-all">
                  {ev.tool_input}
                </pre>
              )}
              {ev.tool_name === "tool_output" && (
                <pre className="mt-1 max-h-40 overflow-auto text-[11px] text-[var(--label-2)] whitespace-pre-wrap break-all">
                  {ev.content}
                </pre>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

import { useEffect, useMemo, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  AlertCircle,
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  FileDown,
  FileText,
  GitBranch,
  RefreshCw,
  Rocket,
  Sparkles,
  Terminal,
  Wrench,
} from "lucide-react";
import { api } from "../lib/api";
import { useI18n } from "../i18n";
import { IdeBrandIcon } from "./BrandIcons";
import { formatTokens } from "./ToolBadge";
import type {
  Event,
  HandoffPackage,
  HandoffTarget,
  LaunchResult,
  RawTarget,
  RawTransferResult,
  SessionDetail,
} from "../types/ucf";

export type PreviewTab = "brief" | "transcript" | "artifacts" | "handoff";

interface SessionPreviewProps {
  detail: SessionDetail | null;
  loading: boolean;
  activeTab: PreviewTab;
  onTabChange: (tab: PreviewTab) => void;
  onOpenSettings: () => void;
}

type TimelineItem =
  | { kind: "message"; event: Event }
  | { kind: "tools"; id: number; events: Event[]; hasError: boolean };

function groupTranscriptEvents(events: Event[], includeRawOutputs: boolean): TimelineItem[] {
  const filtered = includeRawOutputs
    ? events
    : events.filter((e) => e.role !== "tool" || e.tool_name !== "tool_output" || e.is_error);

  const items: TimelineItem[] = [];
  for (const ev of filtered) {
    if (ev.role === "tool") {
      const last = items[items.length - 1];
      if (last && last.kind === "tools") {
        last.events.push(ev);
        if (ev.is_error) last.hasError = true;
      } else {
        items.push({
          kind: "tools",
          id: ev.seq,
          events: [ev],
          hasError: ev.is_error,
        });
      }
    } else {
      items.push({ kind: "message", event: ev });
    }
  }
  return items;
}

export function SessionPreview({
  detail,
  loading,
  activeTab,
  onTabChange,
  onOpenSettings,
}: SessionPreviewProps) {
  const { t } = useI18n();
  const [showRawOutputs, setShowRawOutputs] = useState(false);

  // Brief intelligence extraction
  const intelligence = useMemo(() => {
    if (!detail) return null;
    const users = detail.events.filter((e) => e.role === "user" && e.content.trim());
    const dialog = detail.events.filter(
      (e) => (e.role === "user" || e.role === "assistant") && e.content.trim()
    );
    const edits = new Set<string>();
    const cmds: string[] = [];
    let errors = 0;

    for (const ev of detail.events) {
      if (ev.is_error) errors += 1;
      if (ev.role === "tool") {
        if (ev.tool_kind?.kind === "edit_file" && ev.tool_input) {
          edits.add(ev.tool_input.slice(0, 96));
        } else if (ev.tool_kind?.kind === "run_command" && ev.tool_input) {
          cmds.push(ev.tool_input.slice(0, 110));
        }
      }
    }

    return {
      initialGoal: users[0]?.content ?? detail.session.preview,
      latestDialog: dialog.slice(-2),
      editedFiles: Array.from(edits).slice(0, 6),
      commands: cmds.slice(-4),
      errorCount: errors,
      totalDialog: dialog.length,
    };
  }, [detail]);

  const timeline = useMemo(
    () => (detail ? groupTranscriptEvents(detail.events, showRawOutputs) : []),
    [detail, showRawOutputs]
  );

  if (loading && !detail) {
    return (
      <div className="flex flex-1 items-center justify-center text-[13px] text-[var(--label-3)]">
        {t("loadingDetail")}
      </div>
    );
  }

  if (!detail) {
    return (
      <div className="flex flex-1 items-center justify-center text-[13px] text-[var(--label-3)]">
        {t("selectSessionHint")}
      </div>
    );
  }

  const { session } = detail;

  const tabs: { id: PreviewTab; label: string; count?: number }[] = [
    { id: "brief", label: t("briefTab") },
    { id: "transcript", label: t("transcriptTab"), count: intelligence?.totalDialog },
    { id: "artifacts", label: t("artifactsTab"), count: detail.artifacts.length },
    { id: "handoff", label: t("handoffTab") },
  ];

  return (
    <div className="flex flex-1 flex-col overflow-hidden bg-[var(--bg)] select-text">
      {/* Compact quiet header */}
      <div className="border-b border-[var(--separator)] px-5 pt-4 pb-3 space-y-2.5">
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0 space-y-1">
            <div className="flex items-center gap-2">
              <IdeBrandIcon tool={session.source_tool} size={15} className="shrink-0" />
              <h1 className="text-[15px] font-semibold text-[var(--label)] leading-snug truncate">
                {session.title}
              </h1>
            </div>
            <div className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-[11.5px] text-[var(--label-2)] font-mono">
              {session.workspace_path && (
                <span className="truncate max-w-[360px]" title={session.workspace_path}>
                  {session.workspace_path}
                </span>
              )}
              {session.git_branch && (
                <span className="inline-flex items-center gap-1 text-[var(--label-3)]">
                  <GitBranch className="h-3 w-3" />
                  {session.git_branch}
                </span>
              )}
              {session.model && (
                <span className="text-[var(--label-3)]">{session.model}</span>
              )}
              {session.token_estimate > 0 && (
                <span className="text-[var(--label-3)]">
                  {formatTokens(session.token_estimate)}
                </span>
              )}
            </div>
          </div>
        </div>

        {/* Apple-style Segmented Control */}
        <div className="flex items-center justify-between gap-2">
          <div className="inline-flex items-center rounded-lg bg-[var(--fill-2)] p-0.5">
            {tabs.map((item) => {
              const active = activeTab === item.id;
              return (
                <button
                  key={item.id}
                  onClick={() => onTabChange(item.id)}
                  className={`inline-flex items-center gap-1.5 rounded-[6px] px-2.5 py-1 text-[12px] font-medium transition ${
                    active
                      ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                      : "text-[var(--label-2)] hover:text-[var(--label)]"
                  }`}
                >
                  {item.label}
                  {item.count !== undefined && item.count > 0 && (
                    <span className="text-[10.5px] text-[var(--label-3)]">
                      {item.count}
                    </span>
                  )}
                </button>
              );
            })}
          </div>

          {activeTab === "transcript" && (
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

      {/* Body */}
      {activeTab === "brief" && intelligence && (
        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-4">
          {/* Initial Goal */}
          <section className="space-y-1.5">
            <h3 className="text-[11.5px] font-semibold text-[var(--label-2)]">
              {t("goalHeading")}
            </h3>
            <div className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] px-3.5 py-2.5 text-[13px] text-[var(--label)] leading-relaxed whitespace-pre-wrap line-clamp-5">
              {intelligence.initialGoal}
            </div>
          </section>

          {/* Compact Activity Metrics */}
          {(intelligence.editedFiles.length > 0 ||
            intelligence.commands.length > 0 ||
            intelligence.errorCount > 0) && (
            <section className="space-y-2">
              <h3 className="text-[11.5px] font-semibold text-[var(--label-2)]">
                {t("activityHeading")}
              </h3>
              <div className="grid grid-cols-3 gap-2">
                <div className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] px-3 py-2">
                  <div className="text-[11px] text-[var(--label-2)]">
                    {t("editedFiles")}
                  </div>
                  <div className="mt-0.5 text-[18px] font-semibold text-[var(--label)]">
                    {intelligence.editedFiles.length}
                  </div>
                </div>
                <div className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] px-3 py-2">
                  <div className="text-[11px] text-[var(--label-2)]">
                    {t("commandsRun")}
                  </div>
                  <div className="mt-0.5 text-[18px] font-semibold text-[var(--label)]">
                    {intelligence.commands.length}
                  </div>
                </div>
                <div className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] px-3 py-2">
                  <div className="text-[11px] text-[var(--label-2)]">
                    {t("errorsFound")}
                  </div>
                  <div
                    className={`mt-0.5 text-[18px] font-semibold ${
                      intelligence.errorCount > 0
                        ? "text-[var(--red)]"
                        : "text-[var(--label)]"
                    }`}
                  >
                    {intelligence.errorCount}
                  </div>
                </div>
              </div>

              {intelligence.commands.length > 0 && (
                <div className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] px-3 py-2 space-y-1">
                  {intelligence.commands.map((cmd, idx) => (
                    <div
                      key={idx}
                      className="flex items-center gap-2 text-[11.5px] font-mono text-[var(--label-2)] truncate"
                    >
                      <Terminal className="h-3 w-3 shrink-0 text-[var(--label-3)]" />
                      <span className="truncate">{cmd}</span>
                    </div>
                  ))}
                </div>
              )}
            </section>
          )}

          {/* Artifacts quick jump */}
          {detail.artifacts.length > 0 && (
            <section className="space-y-1.5">
              <h3 className="text-[11.5px] font-semibold text-[var(--label-2)]">
                {t("artifactsHeading")}
              </h3>
              <div className="flex flex-wrap gap-1.5">
                {detail.artifacts.map((art) => (
                  <button
                    key={art.path}
                    onClick={() => onTabChange("artifacts")}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-[var(--separator)] bg-[var(--bg-2)] px-2.5 py-1.5 text-[12px] text-[var(--label)] hover:border-[var(--separator-strong)] transition"
                  >
                    <FileText className="h-3.5 w-3.5 text-[var(--accent-text)]" />
                    {art.name}
                  </button>
                ))}
              </div>
            </section>
          )}

          {/* Latest Context */}
          {intelligence.latestDialog.length > 0 && (
            <section className="space-y-2">
              <h3 className="text-[11.5px] font-semibold text-[var(--label-2)]">
                {t("recentHeading")}
              </h3>
              <div className="space-y-2.5">
                {intelligence.latestDialog.map((ev) => (
                  <div
                    key={ev.seq}
                    className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] px-3.5 py-3"
                  >
                    <div className="mb-1 text-[11px] font-semibold text-[var(--label-2)]">
                      {ev.role === "user" ? t("userRole") : t("assistantRole")}
                    </div>
                    <div className="cb-prose">
                      <ReactMarkdown remarkPlugins={[remarkGfm]}>
                        {ev.content.length > 1600
                          ? `${ev.content.slice(0, 1600)}\n…`
                          : ev.content}
                      </ReactMarkdown>
                    </div>
                  </div>
                ))}
              </div>
            </section>
          )}
        </div>
      )}

      {activeTab === "transcript" && (
        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-3">
          {timeline.length === 0 ? (
            <div className="text-[13px] text-[var(--label-3)]">{t("noEvents")}</div>
          ) : (
            timeline.map((item) =>
              item.kind === "message" ? (
                <div
                  key={item.event.seq}
                  className={`rounded-[10px] border px-3.5 py-3 ${
                    item.event.role === "user"
                      ? "border-[var(--separator)] bg-[var(--bg-2)]"
                      : "border-transparent bg-transparent px-1"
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
                <CollapsedToolsGroup
                  key={`tools-${item.id}`}
                  events={item.events}
                  hasError={item.hasError}
                />
              )
            )
          )}
        </div>
      )}

      {activeTab === "artifacts" && (
        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-4">
          {detail.artifacts.length === 0 ? (
            <div className="text-[13px] text-[var(--label-3)]">{t("noArtifacts")}</div>
          ) : (
            detail.artifacts.map((art) => (
              <div
                key={art.path}
                className="rounded-[12px] border border-[var(--separator)] bg-[var(--bg-2)] p-4 space-y-2"
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="text-[13.5px] font-semibold text-[var(--label)]">
                    {art.name}
                  </div>
                  <span className="text-[11px] font-mono text-[var(--label-3)] truncate max-w-[280px]">
                    {art.path}
                  </span>
                </div>
                {art.summary && (
                  <p className="text-[12px] text-[var(--label-2)]">{art.summary}</p>
                )}
                {art.content_preview && (
                  <div className="mt-2 rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] p-3.5 max-h-80 overflow-y-auto cb-prose">
                    <ReactMarkdown remarkPlugins={[remarkGfm]}>
                      {art.content_preview}
                    </ReactMarkdown>
                  </div>
                )}
              </div>
            ))
          )}
        </div>
      )}

      {activeTab === "handoff" && (
        <InlineHandoffStudio
          detail={detail}
          onOpenSettings={onOpenSettings}
        />
      )}
    </div>
  );
}

function CollapsedToolsGroup({
  events,
  hasError,
}: {
  events: Event[];
  hasError: boolean;
}) {
  const { t } = useI18n();
  const [open, setOpen] = useState(hasError);

  return (
    <div className="rounded-[9px] border border-[var(--separator)] bg-[var(--bg-2)]/70">
      <button
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center justify-between px-3 py-1.5 text-[11.5px] text-[var(--label-2)] hover:text-[var(--label)] transition"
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
        <span className="font-mono text-[10.5px] text-[var(--label-3)] truncate max-w-[220px]">
          {Array.from(new Set(events.map((e) => e.tool_name).filter(Boolean)))
            .slice(0, 3)
            .join(", ")}
        </span>
      </button>

      {open && (
        <div className="border-t border-[var(--separator)] divide-y divide-[var(--separator)]">
          {events.map((ev) => (
            <div key={ev.seq} className="px-3 py-2 text-[11.5px] font-mono">
              <div className="flex items-center gap-2">
                <span
                  className={`font-medium ${
                    ev.is_error ? "text-[var(--red)]" : "text-[var(--label)]"
                  }`}
                >
                  {ev.tool_name || "tool"}
                </span>
                {ev.tool_kind && (
                  <span className="text-[10.5px] text-[var(--label-3)]">
                    {ev.tool_kind.kind}
                  </span>
                )}
              </div>
              {ev.tool_input && (
                <pre className="mt-1 text-[11px] text-[var(--label-2)] whitespace-pre-wrap break-all overflow-x-auto">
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

function InlineHandoffStudio({
  detail,
  onOpenSettings,
}: {
  detail: SessionDetail;
  onOpenSettings: () => void;
}) {
  const { t } = useI18n();
  const { session } = detail;

  const defaultTarget: HandoffTarget =
    session.source_tool === "claude_code" ? "codex" : "claude_code";
  const defaultRawTarget: RawTarget =
    session.source_tool === "claude_code" ? "codex" : "claude_code";

  const [mode, setMode] = useState<"smart" | "raw">("smart");
  const [target, setTarget] = useState<HandoffTarget>(defaultTarget);
  const [includeGit, setIncludeGit] = useState(true);
  const [includeArtifacts, setIncludeArtifacts] = useState(true);
  const [customNextStep, setCustomNextStep] = useState("");
  const [pkg, setPkg] = useState<HandoffPackage | null>(null);
  const [editableMarkdown, setEditableMarkdown] = useState("");
  const [loading, setLoading] = useState(false);
  const [aiCompressing, setAiCompressing] = useState(false);
  const [launching, setLaunching] = useState(false);
  const [launchResult, setLaunchResult] = useState<LaunchResult | null>(null);
  const [copiedMd, setCopiedMd] = useState(false);
  const [savedPath, setSavedPath] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const [rawTarget, setRawTarget] = useState<RawTarget>(defaultRawTarget);
  const [rawLoading, setRawLoading] = useState(false);
  const [rawResult, setRawResult] = useState<RawTransferResult | null>(null);
  const [copiedResume, setCopiedResume] = useState(false);

  const regenerate = async (useLlm = false) => {
    if (useLlm) setAiCompressing(true);
    else setLoading(true);
    setError(null);
    setSavedPath(null);
    setLaunchResult(null);
    try {
      const res = await api.generateHandoff(session.id, {
        target,
        include_git_snapshot: includeGit,
        include_artifacts: includeArtifacts,
        max_recent_turns: 12,
        custom_next_step: customNextStep.trim() || null,
        use_llm: useLlm,
      });
      setPkg(res);
      setEditableMarkdown(res.markdown);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
      setAiCompressing(false);
    }
  };

  useEffect(() => {
    if (mode === "smart") {
      regenerate(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.id, target, includeGit, includeArtifacts]);

  const handleCopyMarkdown = async () => {
    await navigator.clipboard.writeText(editableMarkdown);
    setCopiedMd(true);
    setTimeout(() => setCopiedMd(false), 1600);
  };

  const handleExportFile = async () => {
    if (!session.workspace_path) return;
    try {
      const outPath = await api.exportHandoffFile(
        session.workspace_path,
        editableMarkdown
      );
      setSavedPath(outPath);
    } catch (e) {
      setError(String(e));
    }
  };

  const handleLaunch = async () => {
    setLaunching(true);
    setError(null);
    try {
      const res = await api.launchHandoffTarget({
        target,
        workspacePath: session.workspace_path,
        title: session.title,
        markdown: editableMarkdown,
      });
      setLaunchResult(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setLaunching(false);
    }
  };

  const handleRawTransfer = async (launchNow: boolean) => {
    setRawLoading(true);
    setError(null);
    setRawResult(null);
    try {
      const res = await api.rawNativeTransfer(session.id, rawTarget, launchNow);
      setRawResult(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setRawLoading(false);
    }
  };

  const handleCopyResume = async () => {
    if (!rawResult) return;
    await navigator.clipboard.writeText(rawResult.resume_command);
    setCopiedResume(true);
    setTimeout(() => setCopiedResume(false), 1600);
  };

  const targets: { id: HandoffTarget; label: string }[] = [
    { id: "claude_code", label: "Claude Code" },
    { id: "codex", label: "Codex" },
    { id: "antigravity", label: "Antigravity" },
  ];

  const targetName =
    targets.find((x) => x.id === target)?.label ?? "Target";

  return (
    <div className="flex flex-1 flex-col overflow-hidden px-5 py-4 gap-3">
      {/* Mode Switcher */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="inline-flex rounded-lg bg-[var(--fill-2)] p-0.5 text-[12px]">
          <button
            onClick={() => setMode("smart")}
            className={`rounded-[6px] px-2.5 py-1 font-medium transition ${
              mode === "smart"
                ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                : "text-[var(--label-2)] hover:text-[var(--label)]"
            }`}
          >
            {t("smartMode")}
          </button>
          <button
            onClick={() => setMode("raw")}
            className={`rounded-[6px] px-2.5 py-1 font-medium transition ${
              mode === "raw"
                ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                : "text-[var(--label-2)] hover:text-[var(--label)]"
            }`}
          >
            {t("rawMode")}
          </button>
        </div>

        {mode === "smart" && pkg && (
          <span className="text-[11.5px] font-mono text-[var(--label-2)]">
            {pkg.compression_mode} · {t("approxTokens", { n: pkg.estimated_tokens })}
          </span>
        )}
      </div>

      {error && (
        <div className="rounded-[9px] border border-[var(--red)]/30 bg-[var(--red)]/10 px-3 py-2 text-[12px] text-[var(--red)]">
          {error}
        </div>
      )}

      {mode === "smart" ? (
        <>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-1.5">
              {targets.map((item) => (
                <button
                  key={item.id}
                  onClick={() => setTarget(item.id)}
                  className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 text-[12px] font-medium transition ${
                    target === item.id
                      ? "border-[var(--accent)] bg-[var(--bg-selected)] text-[var(--accent-text)]"
                      : "border-[var(--separator)] bg-[var(--bg-2)] text-[var(--label-2)] hover:text-[var(--label)]"
                  }`}
                >
                  {item.id !== "generic" && (
                    <IdeBrandIcon tool={item.id} size={13} />
                  )}
                  {item.label}
                </button>
              ))}
            </div>

            <div className="flex items-center gap-3 text-[12px] text-[var(--label-2)] select-none">
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={includeGit}
                  onChange={(e) => setIncludeGit(e.target.checked)}
                  className="accent-[var(--accent)]"
                />
                {t("includeGit")}
              </label>
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={includeArtifacts}
                  onChange={(e) => setIncludeArtifacts(e.target.checked)}
                  className="accent-[var(--accent)]"
                />
                {t("includeArtifacts")}
              </label>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <input
              type="text"
              value={customNextStep}
              onChange={(e) => setCustomNextStep(e.target.value)}
              placeholder={t("nextStepPlaceholder")}
              className="flex-1 rounded-[8px] border border-[var(--separator)] bg-[var(--bg-2)] px-3 py-1.5 text-[12.5px] text-[var(--label)] placeholder:text-[var(--placeholder)] focus:border-[var(--accent)] focus:outline-none"
            />
            <button
              onClick={() => regenerate(false)}
              disabled={loading || aiCompressing}
              className="inline-flex items-center gap-1.5 rounded-[8px] border border-[var(--separator)] bg-[var(--bg-2)] px-2.5 py-1.5 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)] disabled:opacity-50"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
              {t("ruleDraft")}
            </button>
            <button
              onClick={() => regenerate(true)}
              disabled={loading || aiCompressing}
              title="Configure LLM in Settings"
              className="inline-flex items-center gap-1.5 rounded-[8px] border border-[var(--separator-strong)] bg-[var(--bg-elevated)] px-2.5 py-1.5 text-[12px] font-medium text-[var(--label)] hover:border-[var(--accent)] disabled:opacity-50"
            >
              <Sparkles className={`h-3.5 w-3.5 text-[var(--accent)] ${aiCompressing ? "animate-pulse" : ""}`} />
              {aiCompressing ? t("compressing") : t("aiCompress")}
            </button>
          </div>

          {launchResult && (
            <div className="rounded-[9px] border border-[var(--green)]/30 bg-[var(--green)]/10 px-3 py-2 text-[12px] text-[var(--green)]">
              {launchResult.message}
            </div>
          )}

          {savedPath && (
            <div className="text-[11.5px] text-[var(--green)] truncate">
              {t("savedTo", { path: savedPath })}
            </div>
          )}

          <textarea
            value={editableMarkdown}
            onChange={(e) => setEditableMarkdown(e.target.value)}
            className="flex-1 w-full resize-none rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] p-3.5 font-mono text-[12px] leading-relaxed text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
          />

          <div className="flex items-center justify-between gap-2 pt-1">
            <button
              onClick={onOpenSettings}
              className="text-[11.5px] text-[var(--label-2)] hover:text-[var(--label)] underline underline-offset-2"
            >
              {t("llmSection")} →
            </button>
            <div className="flex items-center gap-2">
              {session.workspace_path && (
                <button
                  onClick={handleExportFile}
                  className="inline-flex items-center gap-1.5 rounded-[8px] border border-[var(--separator)] bg-[var(--bg-2)] px-3 py-1.5 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)]"
                >
                  <FileDown className="h-3.5 w-3.5" />
                  {t("writeHandoffFile")}
                </button>
              )}
              <button
                onClick={handleCopyMarkdown}
                className="inline-flex items-center gap-1.5 rounded-[8px] border border-[var(--separator)] bg-[var(--bg-2)] px-3 py-1.5 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)]"
              >
                {copiedMd ? (
                  <>
                    <Check className="h-3.5 w-3.5 text-[var(--green)]" />
                    {t("copied")}
                  </>
                ) : (
                  <>
                    <Copy className="h-3.5 w-3.5" />
                    {t("copyBrief")}
                  </>
                )}
              </button>
              <button
                onClick={handleLaunch}
                disabled={launching || !editableMarkdown.trim()}
                className="inline-flex items-center gap-1.5 rounded-[8px] bg-[var(--accent-fill)] px-3.5 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50"
              >
                <Rocket className="h-3.5 w-3.5" />
                {launching ? t("launching") : t("launchIn", { target: targetName })}
              </button>
            </div>
          </div>
        </>
      ) : (
        <div className="flex-1 overflow-y-auto space-y-4 text-[12.5px]">
          <div className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] p-3.5 space-y-1">
            <div className="font-semibold text-[var(--label)]">
              {t("rawIntroTitle")}
            </div>
            <p className="text-[12px] text-[var(--label-2)] leading-relaxed">
              {t("rawIntroDesc")}
            </p>
          </div>

          {session.token_estimate > 30000 && (
            <div className="flex items-start gap-2 rounded-[10px] border border-[var(--orange)]/30 bg-[var(--orange)]/10 p-3 text-[12px] text-[var(--orange)]">
              <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5" />
              <span>
                {t("rawTokenWarning", { n: session.token_estimate.toLocaleString() })}
              </span>
            </div>
          )}

          <div className="grid grid-cols-2 gap-2.5">
            {(
              [
                { id: "claude_code" as RawTarget, name: "Claude Code", desc: t("rawClaudeDesc") },
                { id: "codex" as RawTarget, name: "OpenAI Codex", desc: t("rawCodexDesc") },
              ] as const
            ).map((item) => (
              <button
                key={item.id}
                onClick={() => setRawTarget(item.id)}
                className={`rounded-[10px] border p-3.5 text-left transition space-y-1 ${
                  rawTarget === item.id
                    ? "border-[var(--accent)] bg-[var(--bg-selected)]"
                    : "border-[var(--separator)] bg-[var(--bg-2)] hover:border-[var(--separator-strong)]"
                }`}
              >
                <div className="flex items-center gap-2 font-semibold text-[var(--label)]">
                  <IdeBrandIcon tool={item.id} size={15} />
                  {item.name}
                </div>
                <div className="text-[11.5px] text-[var(--label-2)]">{item.desc}</div>
              </button>
            ))}
          </div>

          <div className="flex items-center gap-2">
            <button
              onClick={() => handleRawTransfer(false)}
              disabled={rawLoading}
              className="inline-flex items-center gap-1.5 rounded-[8px] border border-[var(--separator)] bg-[var(--bg-2)] px-3.5 py-2 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)] disabled:opacity-50"
            >
              <FileDown className="h-3.5 w-3.5" />
              {rawLoading ? t("translating") : t("writeNativeOnly")}
            </button>
            <button
              onClick={() => handleRawTransfer(true)}
              disabled={rawLoading}
              className="inline-flex items-center gap-1.5 rounded-[8px] bg-[var(--accent-fill)] px-4 py-2 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50"
            >
              <Rocket className="h-3.5 w-3.5" />
              {rawLoading
                ? t("launching")
                : t("writeAndResume", {
                    target: rawTarget === "claude_code" ? "Claude Code" : "Codex",
                  })}
            </button>
          </div>

          {rawResult && (
            <div className="rounded-[10px] border border-[var(--green)]/30 bg-[var(--green)]/10 p-3.5 space-y-2">
              <div className="font-medium text-[var(--green)]">
                {t("nativeExported", { n: rawResult.transferred_messages })}
                {rawResult.launched ? t("nativeLaunched") : ""}
              </div>
              <div className="font-mono text-[11px] text-[var(--label-2)] break-all">
                {rawResult.written_path}
              </div>
              <div className="rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] p-2.5">
                <div className="flex items-center justify-between mb-1">
                  <span className="text-[11px] text-[var(--label-2)]">
                    {t("resumeCmd")}
                  </span>
                  <button
                    onClick={handleCopyResume}
                    className="inline-flex items-center gap-1 text-[11px] text-[var(--accent-text)]"
                  >
                    {copiedResume ? (
                      <>
                        <Check className="h-3 w-3" /> {t("copied")}
                      </>
                    ) : (
                      <>
                        <Copy className="h-3 w-3" /> {t("copy")}
                      </>
                    )}
                  </button>
                </div>
                <pre className="text-[11.5px] font-mono text-[var(--label)] whitespace-pre-wrap">
                  {rawResult.resume_command}
                </pre>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

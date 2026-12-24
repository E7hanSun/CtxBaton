import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  FileDown,
  Loader2,
  RefreshCw,
  Rocket,
  Search,
  Sparkles,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import { useI18n } from "../i18n";
import { IdeBrandIcon } from "./BrandIcons";
import {
  basename,
  formatRelativeTimeLocalized,
} from "./ToolBadge";
import type {
  HandoffPackage,
  HandoffTarget,
  LaunchResult,
  RawTarget,
  RawTransferResult,
  SearchHit,
  Session,
  SessionDetail,
  SourceTool,
} from "../types/ucf";

interface RelayFlowViewProps {
  sessions: Session[];
  activeTools: SourceTool[];
  selectedSession: Session | null;
  onSelect: (session: Session) => void;
  syncing: boolean;
  onViewTranscript: (session: Session) => void;
  onOpenSettings: () => void;
}

export function RelayFlowView({
  sessions,
  activeTools,
  selectedSession,
  onSelect,
  syncing,
  onViewTranscript,
  onOpenSettings,
}: RelayFlowViewProps) {
  const { t } = useI18n();

  // Step 1 filter state
  const [query, setQuery] = useState("");
  const [toolFilter, setToolFilter] = useState<SourceTool | null>(null);
  const [hits, setHits] = useState<SearchHit[] | null>(null);

  // Step 2 context state
  const [detail, setDetail] = useState<SessionDetail | null>(null);
  const [includeGit, setIncludeGit] = useState(true);
  const [includeArtifacts, setIncludeArtifacts] = useState(true);
  const [customNextStep, setCustomNextStep] = useState("");
  const [pkg, setPkg] = useState<HandoffPackage | null>(null);
  const [editableMarkdown, setEditableMarkdown] = useState("");
  const [generating, setGenerating] = useState(false);
  const [aiCompressing, setAiCompressing] = useState(false);
  const [copiedMd, setCopiedMd] = useState(false);
  const [savedPath, setSavedPath] = useState<string | null>(null);

  // Step 3 launch & progress dialog state
  const [launchingTarget, setLaunchingTarget] = useState<HandoffTarget | null>(null);
  const [launchResult, setLaunchResult] = useState<LaunchResult | null>(null);
  const [progressModal, setProgressModal] = useState<{
    sourceTool: SourceTool;
    targetTool: SourceTool;
    targetName: string;
    step: "preparing" | "seeding" | "opening" | "done" | "error";
    detail: string;
  } | null>(null);
  const [showRaw, setShowRaw] = useState(false);
  const [rawLoading, setRawLoading] = useState<RawTarget | null>(null);
  const [rawResult, setRawResult] = useState<RawTransferResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Subscribe to real-time backend handoff progress events
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<{
      step: "preparing" | "seeding" | "opening" | "done" | "error";
      target: HandoffTarget;
      detail: string;
    }>("ctxbaton://handoff-progress", (event) => {
      setProgressModal((cur) =>
        cur
          ? {
              ...cur,
              step: event.payload.step,
              detail: event.payload.detail,
            }
          : cur
      );
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});

    return () => {
      unlisten?.();
    };
  }, []);

  // Debounced search inside Step 1
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits(null);
      return;
    }
    const timer = setTimeout(async () => {
      try {
        const res = await api.searchSessions(q, toolFilter, 40);
        setHits(res);
      } catch (e) {
        setError(String(e));
      }
    }, 150);
    return () => clearTimeout(timer);
  }, [query, toolFilter]);

  const listItems: Session[] = hits
    ? hits.map((h) => h.session)
    : toolFilter
      ? sessions.filter((s) => s.source_tool === toolFilter)
      : sessions;

  // Used as given, never looked up in the lists: search reaches sessions that
  // `sessions` does not hold.
  const activeSession = selectedSession;

  // Load metadata detail (for artifact count) when session changes
  useEffect(() => {
    if (!activeSession) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    api
      .getSessionDetail(activeSession.id, 120)
      .then((d) => {
        if (!cancelled) setDetail(d);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [activeSession?.id]);

  const generateDraft = async (useLlm = false) => {
    if (!activeSession) return;
    if (useLlm) setAiCompressing(true);
    else setGenerating(true);
    setError(null);
    setSavedPath(null);
    setLaunchResult(null);
    setRawResult(null);
    try {
      const res = await api.generateHandoff(activeSession.id, {
        target: "generic",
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
      setGenerating(false);
      setAiCompressing(false);
    }
  };

  // Auto-generate draft whenever selection, toggles, or custom next-step change
  useEffect(() => {
    const timer = setTimeout(() => {
      generateDraft(false);
    }, customNextStep.trim() ? 300 : 0);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeSession?.id, includeGit, includeArtifacts, customNextStep]);

  const handleCopy = async () => {
    await navigator.clipboard.writeText(editableMarkdown);
    setCopiedMd(true);
    setTimeout(() => setCopiedMd(false), 1600);
  };

  const handleExportFile = async () => {
    if (!activeSession?.workspace_path) return;
    try {
      const p = await api.exportHandoffFile(
        activeSession.workspace_path,
        editableMarkdown
      );
      setSavedPath(p);
    } catch (e) {
      setError(String(e));
    }
  };

  const handleSendTo = async (
    target: HandoffTarget,
    targetTool: SourceTool,
    targetName: string
  ) => {
    if (!activeSession || !editableMarkdown.trim()) return;
    setLaunchingTarget(target);
    setError(null);
    setLaunchResult(null);
    setProgressModal({
      sourceTool: activeSession.source_tool,
      targetTool,
      targetName,
      step: "preparing",
      detail: t("progressStepPrepare"),
    });
    try {
      const res = await api.launchHandoffTarget({
        target,
        workspacePath: activeSession.workspace_path,
        title: activeSession.title,
        markdown: editableMarkdown,
      });
      setLaunchResult(res);
      setProgressModal((cur) =>
        cur ? { ...cur, step: "done", detail: res.message } : cur
      );
    } catch (e) {
      const msg = String(e);
      setError(msg);
      setProgressModal((cur) =>
        cur ? { ...cur, step: "error", detail: msg } : cur
      );
    } finally {
      setLaunchingTarget(null);
    }
  };

  const handleRawResume = async (target: RawTarget) => {
    if (!activeSession) return;
    const targetName = target === "claude_code" ? "Claude Code" : "OpenAI Codex";
    setRawLoading(target);
    setError(null);
    setRawResult(null);
    setProgressModal({
      sourceTool: activeSession.source_tool,
      targetTool: target,
      targetName,
      step: "seeding",
      detail: t("translating"),
    });
    try {
      const res = await api.rawNativeTransfer(activeSession.id, target, true);
      setRawResult(res);
      setProgressModal((cur) =>
        cur
          ? {
              ...cur,
              step: "done",
              detail: `${t("nativeExported", { n: res.transferred_messages })}${
                res.launched ? t("nativeLaunched") : ""
              }`,
            }
          : cur
      );
    } catch (e) {
      const msg = String(e);
      setError(msg);
      setProgressModal((cur) =>
        cur ? { ...cur, step: "error", detail: msg } : cur
      );
    } finally {
      setRawLoading(null);
    }
  };

  const allTargets: {
    id: HandoffTarget;
    tool: SourceTool;
    name: string;
    desc: string;
  }[] = [
    {
      id: "claude_code",
      tool: "claude_code",
      name: "Claude Code",
      desc: t("claudeLaunchDesc"),
    },
    {
      id: "codex",
      tool: "codex",
      name: "OpenAI Codex",
      desc: t("codexLaunchDesc"),
    },
    {
      id: "antigravity",
      tool: "antigravity",
      name: "Antigravity",
      desc: t("agyLaunchDesc"),
    },
  ];

  // Show only detected/enabled IDEs and exclude the source IDE itself
  const enabledTargets = allTargets.filter((item) =>
    activeTools.includes(item.tool)
  );
  const targets = activeSession
    ? enabledTargets.filter((item) => item.tool !== activeSession.source_tool)
    : enabledTargets;

  const rawTargets: RawTarget[] = (["claude_code", "codex"] as RawTarget[]).filter(
    (rt) =>
      activeTools.includes(rt) &&
      (!activeSession || rt !== activeSession.source_tool)
  );

  return (
    <div className="flex flex-1 overflow-hidden divide-x divide-[var(--separator)]">
      {/* Step 1: Pick a Session */}
      <section className="flex w-[308px] shrink-0 flex-col bg-[var(--bg-2)]/55">
        <div className="px-4 pt-4 pb-3 space-y-2.5 border-b border-[var(--separator)]">
          <div className="flex items-center justify-between">
            <h2 className="text-[12.5px] font-semibold text-[var(--label)]">
              {t("step1Title")}
            </h2>
            <span className="inline-flex items-center gap-1.5 text-[11px] text-[var(--label-2)]">
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  syncing ? "bg-[var(--orange)]" : "bg-[var(--green)]"
                }`}
              />
              {syncing ? t("indexing") : t("liveStatus")}
            </span>
          </div>

          <div className="relative">
            <Search className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-[var(--label-3)]" />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t("searchRelayPlaceholder")}
              className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] pl-8 pr-7 py-1.5 text-[12px] text-[var(--label)] placeholder:text-[var(--placeholder)] focus:border-[var(--accent)] focus:outline-none"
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

          {/* Quiet source filter pills */}
          <div className="inline-flex w-full items-center rounded-[8px] bg-[var(--fill-2)] p-0.5">
            <button
              onClick={() => setToolFilter(null)}
              className={`flex-1 rounded-[6px] py-1 text-[11px] font-medium transition ${
                toolFilter === null
                  ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                  : "text-[var(--label-2)] hover:text-[var(--label)]"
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
                title={
                  tool === "claude_code"
                    ? "Claude Code"
                    : tool === "codex"
                      ? "OpenAI Codex"
                      : "Google Antigravity"
                }
                className={`flex-1 inline-flex items-center justify-center rounded-[6px] py-1 transition ${
                  toolFilter === tool
                    ? "bg-[var(--bg-elevated)] shadow-xs"
                    : "opacity-65 hover:opacity-100"
                }`}
              >
                <IdeBrandIcon tool={tool} size={13} />
              </button>
            ))}
          </div>
        </div>

        <div className="flex-1 overflow-y-auto p-2.5 space-y-1">
          {listItems.length === 0 ? (
            <div className="px-3 py-8 text-center text-[12px] text-[var(--label-3)]">
              {syncing ? t("scanningSessions") : t("emptySessions")}
            </div>
          ) : (
            listItems.slice(0, 80).map((s) => {
              const selected = activeSession?.id === s.id;
              return (
                <button
                  key={s.id}
                  onClick={() => onSelect(s)}
                  className={`w-full rounded-[10px] border p-2.5 text-left transition ${
                    selected
                      ? "border-[var(--accent)] bg-[var(--bg)] shadow-xs"
                      : "border-transparent hover:bg-[var(--bg-hover)]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="inline-flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--label-2)]">
                      <IdeBrandIcon tool={s.source_tool} size={13} />
                      {s.source_tool === "claude_code"
                        ? "Claude"
                        : s.source_tool === "codex"
                          ? "Codex"
                          : "Antigravity"}
                    </span>
                    <span className="text-[10.5px] text-[var(--label-3)]">
                      {formatRelativeTimeLocalized(s.updated_at, t)}
                    </span>
                  </div>
                  <div className="mt-1 text-[12.5px] font-medium text-[var(--label)] line-clamp-2 leading-snug">
                    {s.title}
                  </div>
                  <div className="mt-1 text-[11px] font-mono text-[var(--label-3)] truncate">
                    {basename(s.workspace_path, t("scratchpad"), t("noWorkspace"))}
                    {s.git_branch ? ` · ${s.git_branch}` : ""}
                  </div>
                </button>
              );
            })
          )}
        </div>
      </section>

      {/* Step 2: Review & Refine Context */}
      <section className="flex flex-1 min-w-0 flex-col overflow-hidden bg-[var(--bg)] select-text">
        <div className="flex items-center justify-between gap-3 border-b border-[var(--separator)] px-5 py-3.5">
          <div className="min-w-0 flex-1">
            <h2 className="text-[12.5px] font-semibold text-[var(--label)]">
              {t("step2Title")}
            </h2>
            {activeSession && (
              <p className="text-[11.5px] text-[var(--label-2)] truncate mt-0.5">
                {activeSession.title}
              </p>
            )}
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            <button
              onClick={() => generateDraft(false)}
              disabled={!activeSession || generating || aiCompressing}
              className="inline-flex items-center gap-1 rounded-[7px] border border-[var(--separator)] bg-[var(--bg-2)] px-2.5 py-1 text-[11.5px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)] disabled:opacity-45"
            >
              <RefreshCw
                className={`h-3 w-3 ${generating ? "animate-spin" : ""}`}
              />
              {t("ruleDraft")}
            </button>
            <button
              onClick={() => generateDraft(true)}
              disabled={!activeSession || generating || aiCompressing}
              className="inline-flex items-center gap-1 rounded-[7px] border border-[var(--separator-strong)] bg-[var(--bg-elevated)] px-2.5 py-1 text-[11.5px] font-medium text-[var(--label)] hover:border-[var(--accent)] disabled:opacity-45"
            >
              <Sparkles
                className={`h-3 w-3 text-[var(--accent)] ${
                  aiCompressing ? "animate-pulse" : ""
                }`}
              />
              {aiCompressing ? t("compressing") : t("aiCompress")}
            </button>
          </div>
        </div>

        <div className="flex flex-1 flex-col overflow-hidden px-5 py-3.5 gap-3">
          {/* Context Toggles + Custom Next Step */}
          <div className="flex flex-wrap items-center justify-between gap-2 text-[12px] text-[var(--label-2)] select-none">
            <div className="flex items-center gap-4">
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
                {t("includeArtifacts")} ({detail?.artifacts.length ?? 0})
              </label>
            </div>
            {pkg && (
              <span className="font-mono text-[11px] text-[var(--label-3)]">
                {pkg.redacted_secrets > 0 &&
                  `${t("redactedSecrets", { n: pkg.redacted_secrets })} · `}
                {t("approxTokens", { n: pkg.estimated_tokens })}
              </span>
            )}
          </div>

          <input
            type="text"
            value={customNextStep}
            onChange={(e) => setCustomNextStep(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") generateDraft(false);
            }}
            placeholder={t("nextStepPlaceholder")}
            className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg-2)] px-3 py-1.5 text-[12px] text-[var(--label)] placeholder:text-[var(--placeholder)] focus:border-[var(--accent)] focus:outline-none"
          />

          {error && (
            <div className="rounded-[9px] border border-[var(--red)]/30 bg-[var(--red)]/10 px-3 py-2 text-[12px] text-[var(--red)]">
              {error}
            </div>
          )}

          {/* Editable Handoff Package */}
          <textarea
            value={editableMarkdown}
            onChange={(e) => setEditableMarkdown(e.target.value)}
            placeholder={t("selectSessionHint")}
            className="flex-1 w-full resize-none rounded-[10px] border border-[var(--separator)] bg-[var(--bg-2)] p-3.5 font-mono text-[12px] leading-relaxed text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
          />

          {/* Compact footer actions */}
          <div className="flex flex-wrap items-center justify-between gap-2 text-[11.5px]">
            <div className="flex items-center gap-3">
              {activeSession && (
                <button
                  onClick={() => onViewTranscript(activeSession)}
                  className="text-[var(--accent-text)] hover:underline"
                >
                  {t("viewTranscriptLink")}
                </button>
              )}
              <button
                onClick={onOpenSettings}
                className="text-[var(--label-3)] hover:text-[var(--label)]"
              >
                {t("llmSection")}
              </button>
            </div>

            <div className="flex items-center gap-1.5 min-w-0">
              {activeSession?.workspace_path && (
                <button
                  onClick={handleExportFile}
                  title={`${activeSession.workspace_path}/.ctxbaton/handoff.md`}
                  className="inline-flex items-center gap-1 rounded-[7px] border border-[var(--separator)] bg-[var(--bg-2)] px-2.5 py-1 text-[11.5px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)]"
                >
                  <FileDown className="h-3 w-3" />
                  .ctxbaton/handoff.md
                </button>
              )}
              <button
                onClick={handleCopy}
                disabled={!editableMarkdown.trim()}
                className="inline-flex items-center gap-1 rounded-[7px] border border-[var(--separator)] bg-[var(--bg-2)] px-2.5 py-1 text-[11.5px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)] disabled:opacity-45"
              >
                {copiedMd ? (
                  <>
                    <Check className="h-3 w-3 text-[var(--green)]" />
                    {t("copied")}
                  </>
                ) : (
                  <>
                    <Copy className="h-3 w-3" />
                    {t("copyBrief")}
                  </>
                )}
              </button>
            </div>
          </div>

          {savedPath && (
            <div className="rounded-[8px] border border-[var(--green)]/30 bg-[var(--green)]/10 px-2.5 py-1.5 font-mono text-[11px] text-[var(--green)] truncate select-all">
              {t("saved")} · {savedPath}
            </div>
          )}
        </div>
      </section>

      {/* Step 3: Send To Target IDE */}
      <section className="flex w-[264px] shrink-0 flex-col justify-between bg-[var(--bg-2)]/40 p-4 overflow-y-auto">
        <div className="space-y-3">
          <h2 className="text-[12.5px] font-semibold text-[var(--label)]">
            {t("step3Title")}
          </h2>

          <div className="space-y-2">
            {targets.map((item) => {
              const busy = launchingTarget === item.id;
              return (
                <button
                  key={item.id}
                  disabled={!activeSession || launchingTarget !== null}
                  onClick={() => handleSendTo(item.id, item.tool, item.name)}
                  className="group w-full rounded-[12px] border border-[var(--separator)] bg-[var(--bg)] p-3.5 text-left transition hover:border-[var(--accent)] hover:shadow-xs disabled:opacity-45"
                >
                  <div className="flex items-center justify-between">
                    <span className="inline-flex items-center gap-2 text-[13px] font-semibold text-[var(--label)]">
                      <IdeBrandIcon tool={item.tool} size={16} />
                      {busy ? t("launching") : item.name}
                    </span>
                    <ArrowRight className="h-3.5 w-3.5 text-[var(--label-3)] group-hover:text-[var(--accent)] transition" />
                  </div>
                  <p className="mt-1 text-[11.5px] text-[var(--label-2)] leading-snug">
                    {item.desc}
                  </p>
                </button>
              );
            })}
          </div>

          {launchResult && (
            <div className="rounded-[10px] border border-[var(--green)]/30 bg-[var(--green)]/10 p-3 text-[11.5px] text-[var(--green)] leading-relaxed select-text">
              {launchResult.message}
            </div>
          )}
        </div>

        {/* Collapsible Advanced: Native --resume Transfer */}
        <div className="mt-4 pt-3 border-t border-[var(--separator)] space-y-2">
          <button
            onClick={() => setShowRaw((v) => !v)}
            className="flex w-full items-center justify-between text-[11.5px] font-medium text-[var(--label-2)] hover:text-[var(--label)]"
          >
            <span>{t("advancedRawToggle")}</span>
            {showRaw ? (
              <ChevronDown className="h-3.5 w-3.5" />
            ) : (
              <ChevronRight className="h-3.5 w-3.5" />
            )}
          </button>

          {showRaw && activeSession && (
            <div className="space-y-2 pt-1">
              {activeSession.token_estimate > 30000 && (
                <div className="flex items-start gap-1.5 rounded-[8px] border border-[var(--orange)]/30 bg-[var(--orange)]/10 p-2 text-[11px] text-[var(--orange)]">
                  <AlertTriangle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
                  <span>
                    {t("rawTokenWarning", {
                      n: activeSession.token_estimate.toLocaleString(),
                    })}
                  </span>
                </div>
              )}

              {rawTargets.map((rt) => (
                <button
                  key={rt}
                  onClick={() => handleRawResume(rt)}
                  disabled={rawLoading !== null}
                  className="flex w-full items-center justify-center gap-1.5 rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1.5 text-[11.5px] font-medium text-[var(--label)] hover:border-[var(--accent)] disabled:opacity-45"
                >
                  <Rocket className="h-3 w-3" />
                  {rawLoading === rt
                    ? t("translating")
                    : rt === "claude_code"
                      ? "claude --resume"
                      : "codex resume"}
                </button>
              ))}

              {rawResult && (
                <div className="rounded-[8px] border border-[var(--green)]/30 bg-[var(--green)]/10 p-2 text-[11px] text-[var(--green)] select-text">
                  {t("nativeExported", { n: rawResult.transferred_messages })}
                  {rawResult.launched ? t("nativeLaunched") : ""}
                  {rawResult.redacted_secrets > 0 &&
                    ` · ${t("redactedSecrets", { n: rawResult.redacted_secrets })}`}
                </div>
              )}
            </div>
          )}
        </div>
      </section>

      {/* Live Handoff Progress Modal */}
      {progressModal && (
        <HandoffProgressDialog
          state={progressModal}
          onClose={() => setProgressModal(null)}
        />
      )}
    </div>
  );
}

function HandoffProgressDialog({
  state,
  onClose,
}: {
  state: {
    sourceTool: SourceTool;
    targetTool: SourceTool;
    targetName: string;
    step: "preparing" | "seeding" | "opening" | "done" | "error";
    detail: string;
  };
  onClose: () => void;
}) {
  const { t } = useI18n();
  const order = ["preparing", "seeding", "opening", "done"];
  const curIndex =
    state.step === "error" ? -1 : order.indexOf(state.step);

  const steps: { key: "preparing" | "seeding" | "opening"; label: string }[] = [
    { key: "preparing", label: t("progressStepPrepare") },
    { key: "seeding", label: t("progressStepSeed") },
    { key: "opening", label: t("progressStepOpen") },
  ];

  const isFinished = state.step === "done" || state.step === "error";

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/35 backdrop-blur-sm p-4">
      {/* The overlay covers the title bar, so it carries its own drag region. */}
      <div data-tauri-drag-region className="absolute inset-x-0 top-0 h-[52px]" />
      <div className="relative w-full max-w-[390px] rounded-[16px] border border-[var(--separator-strong)] bg-[var(--bg)] shadow-2xl overflow-hidden">
        {/* Top transfer pair */}
        <div className="flex flex-col items-center gap-2.5 border-b border-[var(--separator)] bg-[var(--bg-2)]/70 px-6 py-5">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 items-center justify-center rounded-[11px] border border-[var(--separator)] bg-[var(--bg)]">
              <IdeBrandIcon tool={state.sourceTool} size={20} />
            </div>
            <ArrowRight
              className={`h-4 w-4 ${
                isFinished
                  ? state.step === "done"
                    ? "text-[var(--green)]"
                    : "text-[var(--red)]"
                  : "text-[var(--accent)] animate-pulse"
              }`}
            />
            <div className="flex h-10 w-10 items-center justify-center rounded-[11px] border border-[var(--separator)] bg-[var(--bg)]">
              <IdeBrandIcon tool={state.targetTool} size={20} />
            </div>
          </div>

          <div className="text-[14px] font-semibold text-[var(--label)]">
            {state.step === "done"
              ? t("progressDoneTitle")
              : state.step === "error"
                ? t("progressErrorTitle")
                : `${t("progressTitle")} · ${state.targetName}`}
          </div>
        </div>

        {/* Step checklist */}
        <div className="px-5 py-4 space-y-2.5">
          {steps.map((s, idx) => {
            const done = state.step === "done" || curIndex > idx;
            const active = state.step !== "error" && curIndex === idx;
            return (
              <div
                key={s.key}
                className="flex items-center gap-2.5 text-[12.5px]"
              >
                {done ? (
                  <CheckCircle2 className="h-4 w-4 shrink-0 text-[var(--green)]" />
                ) : active ? (
                  <Loader2 className="h-4 w-4 shrink-0 text-[var(--accent)] animate-spin" />
                ) : (
                  <span className="h-4 w-4 shrink-0 rounded-full border border-[var(--separator-strong)]" />
                )}
                <span
                  className={
                    done || active
                      ? "text-[var(--label)] font-medium"
                      : "text-[var(--label-3)]"
                  }
                >
                  {s.label}
                </span>
              </div>
            );
          })}

          <div
            className={`mt-3 rounded-[9px] border px-3 py-2 text-[11.5px] leading-relaxed select-text ${
              state.step === "error"
                ? "border-[var(--red)]/30 bg-[var(--red)]/10 text-[var(--red)]"
                : state.step === "done"
                  ? "border-[var(--green)]/30 bg-[var(--green)]/10 text-[var(--green)]"
                  : "border-[var(--separator)] bg-[var(--bg-2)] text-[var(--label-2)]"
            }`}
          >
            {state.step === "error" && (
              <AlertCircle className="inline h-3.5 w-3.5 mr-1 -mt-0.5" />
            )}
            {state.detail}
          </div>
        </div>

        {/* Footer */}
        <div className="flex justify-end border-t border-[var(--separator)] bg-[var(--bg-2)]/50 px-5 py-3">
          <button
            onClick={onClose}
            disabled={!isFinished}
            className={`rounded-[8px] px-4 py-1.5 text-[12px] font-medium transition ${
              isFinished
                ? "bg-[var(--accent-fill)] text-white hover:opacity-90"
                : "border border-[var(--separator)] bg-[var(--bg)] text-[var(--label-3)] cursor-not-allowed"
            }`}
          >
            {state.step === "done" ? t("doneBtn") : t("closeBtn")}
          </button>
        </div>
      </div>
    </div>
  );
}

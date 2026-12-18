import { useEffect, useState } from "react";
import {
  AlertTriangle,
  ArrowRightLeft,
  Check,
  Copy,
  FileDown,
  GitBranch,
  RefreshCw,
  Rocket,
  Settings,
  Sparkles,
  Terminal,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  HandoffPackage,
  HandoffTarget,
  LaunchResult,
  RawTarget,
  RawTransferResult,
  Session,
} from "../types/ucf";

interface HandoffModalProps {
  session: Session;
  onClose: () => void;
  onOpenSettings: () => void;
}

const TARGETS: { id: HandoffTarget; label: string }[] = [
  { id: "claude_code", label: "Claude Code" },
  { id: "codex", label: "OpenAI Codex" },
  { id: "antigravity", label: "Google Antigravity" },
  { id: "generic", label: "Generic Markdown" },
];

export function HandoffModal({
  session,
  onClose,
  onOpenSettings,
}: HandoffModalProps) {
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
  const [copiedCmd, setCopiedCmd] = useState(false);
  const [savedPath, setSavedPath] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Raw Native Transfer state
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
    setTimeout(() => setCopiedMd(false), 1800);
  };

  const handleCopyCmd = async () => {
    if (!pkg?.cli_launch_command) return;
    await navigator.clipboard.writeText(pkg.cli_launch_command);
    setCopiedCmd(true);
    setTimeout(() => setCopiedCmd(false), 1800);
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
    setTimeout(() => setCopiedResume(false), 1800);
  };

  const targetLabel = TARGETS.find((t) => t.id === target)?.label ?? "Target";

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-6">
      <div className="flex h-[86vh] w-full max-w-4xl flex-col overflow-hidden rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-slate-800 px-6 py-4">
          <div className="space-y-1">
            <div className="flex items-center gap-3">
              <h2 className="text-base font-semibold text-white">
                Handoff Studio
              </h2>
              <div className="flex rounded-lg border border-slate-800 bg-slate-950 p-0.5 text-xs">
                <button
                  onClick={() => setMode("smart")}
                  className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 font-medium transition ${
                    mode === "smart"
                      ? "bg-indigo-500 text-white"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  <Sparkles className="h-3 w-3" />
                  Smart Handoff
                </button>
                <button
                  onClick={() => setMode("raw")}
                  className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 font-medium transition ${
                    mode === "raw"
                      ? "bg-emerald-600 text-white"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  <ArrowRightLeft className="h-3 w-3" />
                  Raw Native --resume
                </button>
              </div>
              {mode === "smart" && pkg && (
                <span
                  className={`rounded-md px-2 py-0.5 text-[10px] font-medium ${
                    pkg.compression_mode.startsWith("llm:")
                      ? "bg-violet-500/20 text-violet-300 border border-violet-500/30"
                      : "bg-slate-800 text-slate-400"
                  }`}
                >
                  {pkg.compression_mode}
                </span>
              )}
            </div>
            <p className="text-xs text-slate-400 truncate max-w-2xl">
              {session.title}
            </p>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              onClick={onOpenSettings}
              title="Configure LLM & Launcher settings"
              className="rounded-lg p-1.5 text-slate-400 hover:bg-slate-800 hover:text-white"
            >
              <Settings className="h-4 w-4" />
            </button>
            <button
              onClick={onClose}
              className="rounded-lg p-1.5 text-slate-400 hover:bg-slate-800 hover:text-white"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        {mode === "smart" ? (
          <>
            {/* Smart Controls */}
            <div className="border-b border-slate-800 bg-slate-950/60 px-6 py-3 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-2">
                  <span className="text-xs font-medium text-slate-400">
                    Target:
                  </span>
                  <div className="flex gap-1.5">
                    {TARGETS.map((t) => (
                      <button
                        key={t.id}
                        onClick={() => setTarget(t.id)}
                        className={`rounded-lg px-2.5 py-1 text-xs font-medium transition ${
                          target === t.id
                            ? "bg-indigo-500 text-white"
                            : "bg-slate-800 text-slate-300 hover:bg-slate-700"
                        }`}
                      >
                        {t.label}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="flex items-center gap-4 text-xs text-slate-300">
                  <label className="flex items-center gap-1.5 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={includeGit}
                      onChange={(e) => setIncludeGit(e.target.checked)}
                      className="rounded border-slate-700 bg-slate-800 accent-indigo-500"
                    />
                    <GitBranch className="h-3.5 w-3.5 text-slate-400" />
                    Live Git Snapshot
                  </label>
                  <label className="flex items-center gap-1.5 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={includeArtifacts}
                      onChange={(e) => setIncludeArtifacts(e.target.checked)}
                      className="rounded border-slate-700 bg-slate-800 accent-indigo-500"
                    />
                    Artifacts
                  </label>
                </div>
              </div>

              <div className="flex items-center gap-2">
                <input
                  type="text"
                  value={customNextStep}
                  onChange={(e) => setCustomNextStep(e.target.value)}
                  placeholder="Optional: override Section 5 (Next Step instructions for the incoming agent)..."
                  className="flex-1 rounded-lg border border-slate-800 bg-slate-900 px-3 py-1.5 text-xs text-slate-200 placeholder:text-slate-500 focus:border-indigo-500 focus:outline-none"
                />
                <button
                  onClick={() => regenerate(false)}
                  disabled={loading || aiCompressing}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
                >
                  <RefreshCw
                    className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`}
                  />
                  Rule Draft
                </button>
                <button
                  onClick={() => regenerate(true)}
                  disabled={loading || aiCompressing}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-violet-500/40 bg-violet-500/20 px-3 py-1.5 text-xs font-medium text-violet-200 hover:bg-violet-500/30 disabled:opacity-50"
                >
                  <Sparkles
                    className={`h-3.5 w-3.5 ${aiCompressing ? "animate-pulse" : ""}`}
                  />
                  {aiCompressing ? "Compressing..." : "AI Compress"}
                </button>
              </div>
            </div>

            {/* Editable Markdown Preview */}
            <div className="flex-1 overflow-hidden p-4 flex flex-col gap-3">
              {error && (
                <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
                  {error}
                </div>
              )}

              {launchResult && (
                <div className="rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-300">
                  {launchResult.message}
                </div>
              )}

              <div className="flex items-center justify-between text-xs text-slate-400">
                <span>Editable Handoff Brief (Markdown)</span>
                {pkg && (
                  <span className="text-emerald-400">
                    ~{pkg.estimated_tokens.toLocaleString()} tokens
                  </span>
                )}
              </div>

              <textarea
                value={editableMarkdown}
                onChange={(e) => setEditableMarkdown(e.target.value)}
                className="flex-1 w-full resize-none rounded-xl border border-slate-800 bg-slate-950 p-4 font-mono text-xs leading-relaxed text-slate-200 focus:border-indigo-500 focus:outline-none"
              />

              {pkg?.cli_launch_command && (
                <div className="rounded-xl border border-slate-800 bg-slate-950/80 p-3">
                  <div className="flex items-center justify-between mb-1.5">
                    <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-slate-400">
                      <Terminal className="h-3.5 w-3.5" />
                      Equivalent CLI Command
                    </span>
                    <button
                      onClick={handleCopyCmd}
                      className="inline-flex items-center gap-1 text-[11px] text-indigo-400 hover:text-indigo-300"
                    >
                      {copiedCmd ? (
                        <>
                          <Check className="h-3 w-3" /> Copied
                        </>
                      ) : (
                        <>
                          <Copy className="h-3 w-3" /> Copy
                        </>
                      )}
                    </button>
                  </div>
                  <pre className="overflow-x-auto text-[11px] text-emerald-300 font-mono whitespace-pre-wrap">
                    {pkg.cli_launch_command}
                  </pre>
                </div>
              )}
            </div>

            {/* Smart Footer */}
            <div className="flex items-center justify-between border-t border-slate-800 px-6 py-3 bg-slate-950/60">
              <div className="text-xs text-emerald-400 truncate max-w-xs">
                {savedPath ? `Saved: ${savedPath}` : ""}
              </div>
              <div className="flex items-center gap-2">
                {session.workspace_path && (
                  <button
                    onClick={handleExportFile}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700"
                  >
                    <FileDown className="h-3.5 w-3.5" />
                    Write .handoff.md
                  </button>
                )}
                <button
                  onClick={handleCopyMarkdown}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700"
                >
                  {copiedMd ? (
                    <>
                      <Check className="h-3.5 w-3.5" /> Copied
                    </>
                  ) : (
                    <>
                      <Copy className="h-3.5 w-3.5" /> Copy Brief
                    </>
                  )}
                </button>
                <button
                  onClick={handleLaunch}
                  disabled={launching || !editableMarkdown.trim()}
                  className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-500 px-4 py-2 text-xs font-semibold text-white hover:bg-indigo-400 disabled:opacity-50"
                >
                  <Rocket className="h-3.5 w-3.5" />
                  {launching ? "Launching..." : `Launch in ${targetLabel}`}
                </button>
              </div>
            </div>
          </>
        ) : (
          /* Raw Native Transfer Mode */
          <div className="flex-1 overflow-y-auto p-6 space-y-5 text-xs">
            <div className="rounded-xl border border-slate-800 bg-slate-950/70 p-4 space-y-2">
              <div className="text-sm font-medium text-white">
                Native JSONL Translation (UCF → Target CLI)
              </div>
              <p className="text-slate-400 leading-relaxed">
                Writes a native session file directly into{" "}
                <code className="text-slate-200">~/.claude/projects/</code> or{" "}
                <code className="text-slate-200">~/.codex/sessions/</code> so you
                can continue with native <code className="text-emerald-300">claude --resume</code>{" "}
                or <code className="text-emerald-300">codex resume</code>. Best for
                short-to-medium sessions (&lt; 30k tokens).
              </p>
            </div>

            {session.token_estimate > 30000 && (
              <div className="flex items-start gap-2.5 rounded-xl border border-amber-500/30 bg-amber-500/10 p-3.5 text-amber-200">
                <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5 text-amber-400" />
                <div>
                  This session is estimated at{" "}
                  <strong>{session.token_estimate.toLocaleString()} tokens</strong>{" "}
                  (&gt; 30k). Smart Handoff is generally more cost-effective; Raw
                  Native Transfer will keep the latest 60 normalized turns.
                </div>
              </div>
            )}

            <div className="space-y-2">
              <div className="text-slate-400 font-medium">Target CLI</div>
              <div className="grid grid-cols-2 gap-3">
                {(
                  [
                    {
                      id: "claude_code" as RawTarget,
                      name: "Claude Code",
                      desc: "Writes ~/.claude/projects/<cwd>/<uuid>.jsonl & runs claude --resume",
                    },
                    {
                      id: "codex" as RawTarget,
                      name: "OpenAI Codex",
                      desc: "Writes ~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl & runs codex resume",
                    },
                  ] as const
                ).map((item) => (
                  <button
                    key={item.id}
                    onClick={() => setRawTarget(item.id)}
                    className={`rounded-xl border p-4 text-left transition ${
                      rawTarget === item.id
                        ? "border-emerald-500/50 bg-emerald-500/10"
                        : "border-slate-800 bg-slate-950/60 hover:border-slate-700"
                    }`}
                  >
                    <div className="text-sm font-semibold text-white">
                      {item.name}
                    </div>
                    <div className="mt-1 text-[11px] text-slate-400">
                      {item.desc}
                    </div>
                  </button>
                ))}
              </div>
            </div>

            {error && (
              <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-rose-300">
                {error}
              </div>
            )}

            <div className="flex items-center gap-3">
              <button
                onClick={() => handleRawTransfer(false)}
                disabled={rawLoading}
                className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-4 py-2.5 font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
              >
                <FileDown className="h-3.5 w-3.5" />
                {rawLoading ? "Translating..." : "Write Native Session File"}
              </button>
              <button
                onClick={() => handleRawTransfer(true)}
                disabled={rawLoading}
                className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-4 py-2.5 font-semibold text-white hover:bg-emerald-500 disabled:opacity-50"
              >
                <Rocket className="h-3.5 w-3.5" />
                {rawLoading
                  ? "Launching..."
                  : `Write & Resume in ${rawTarget === "claude_code" ? "Claude Code" : "Codex"}`}
              </button>
            </div>

            {rawResult && (
              <div className="rounded-xl border border-emerald-500/30 bg-emerald-500/10 p-4 space-y-3">
                <div className="flex items-center justify-between">
                  <span className="font-semibold text-emerald-300">
                    Native session exported ({rawResult.transferred_messages}{" "}
                    turns){rawResult.launched ? " & launched in terminal!" : ""}
                  </span>
                  <span className="font-mono text-[11px] text-slate-300">
                    {rawResult.new_session_id}
                  </span>
                </div>
                <div className="text-[11px] font-mono text-slate-300 break-all">
                  File: {rawResult.written_path}
                </div>
                {rawResult.warnings.map((w, i) => (
                  <div key={i} className="text-[11px] text-amber-300">
                    ⚠ {w}
                  </div>
                ))}
                <div className="rounded-lg border border-slate-800 bg-slate-950 p-3">
                  <div className="flex items-center justify-between mb-1">
                    <span className="text-[11px] text-slate-400">
                      Resume Command
                    </span>
                    <button
                      onClick={handleCopyResume}
                      className="inline-flex items-center gap-1 text-[11px] text-indigo-400 hover:text-indigo-300"
                    >
                      {copiedResume ? (
                        <>
                          <Check className="h-3 w-3" /> Copied
                        </>
                      ) : (
                        <>
                          <Copy className="h-3 w-3" /> Copy
                        </>
                      )}
                    </button>
                  </div>
                  <pre className="text-[11px] font-mono text-emerald-300 whitespace-pre-wrap">
                    {rawResult.resume_command}
                  </pre>
                </div>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

import { useEffect, useState } from "react";
import {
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
    session.source_tool === "claude_code"
      ? "codex"
      : session.source_tool === "codex"
        ? "claude_code"
        : "claude_code";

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
    regenerate(false);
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

  const targetLabel = TARGETS.find((t) => t.id === target)?.label ?? "Target";

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-6">
      <div className="flex h-[86vh] w-full max-w-4xl flex-col overflow-hidden rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-slate-800 px-6 py-4">
          <div>
            <div className="flex items-center gap-2">
              <h2 className="text-base font-semibold text-white">
                Smart Handoff Studio
              </h2>
              {pkg && (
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
            <p className="text-xs text-slate-400 mt-0.5 truncate max-w-2xl">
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

        {/* Controls */}
        <div className="border-b border-slate-800 bg-slate-950/60 px-6 py-3 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <span className="text-xs font-medium text-slate-400">Target:</span>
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
              <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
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

        {/* Footer Actions */}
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
      </div>
    </div>
  );
}

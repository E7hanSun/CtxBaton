import { useEffect, useState } from "react";
import { Check, Save, Settings as SettingsIcon, X } from "lucide-react";
import { api } from "../lib/api";
import type {
  AppSettings,
  LlmProvider,
  TerminalPreference,
} from "../types/ucf";

interface SettingsModalProps {
  onClose: () => void;
}

const PROVIDER_DEFAULTS: Record<
  LlmProvider,
  { label: string; baseUrl: string; model: string; needsKey: boolean }
> = {
  none: {
    label: "Local Rule Engine Only (Free, Offline)",
    baseUrl: "",
    model: "",
    needsKey: false,
  },
  openai_compatible: {
    label: "OpenAI / Compatible API (DeepSeek, OpenRouter, etc.)",
    baseUrl: "https://api.openai.com/v1",
    model: "gpt-4o-mini",
    needsKey: true,
  },
  anthropic: {
    label: "Anthropic Claude",
    baseUrl: "https://api.anthropic.com",
    model: "claude-3-5-haiku-latest",
    needsKey: true,
  },
  gemini: {
    label: "Google Gemini",
    baseUrl: "https://generativelanguage.googleapis.com/v1beta",
    model: "gemini-2.5-flash",
    needsKey: true,
  },
  ollama: {
    label: "Local Ollama (Private, No Key)",
    baseUrl: "http://127.0.0.1:11434",
    model: "qwen2.5-coder:7b",
    needsKey: false,
  },
};

export function SettingsModal({ onClose }: SettingsModalProps) {
  const [settings, setSettings] = useState<AppSettings>({
    llm: { provider: "none", base_url: "", api_key: "", model: "" },
    launcher: {
      terminal: "auto",
      antigravity_ls_address: "",
      antigravity_csrf_token: "",
    },
  });
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .getSettings()
      .then(setSettings)
      .catch((e) => setError(String(e)));
  }, []);

  const handleProviderChange = (provider: LlmProvider) => {
    const def = PROVIDER_DEFAULTS[provider];
    setSettings((prev) => ({
      ...prev,
      llm: {
        ...prev.llm,
        provider,
        base_url: def.baseUrl,
        model: def.model,
      },
    }));
  };

  const handleSave = async () => {
    setSaving(true);
    setError(null);
    try {
      await api.saveSettings(settings);
      setSaved(true);
      setTimeout(() => setSaved(false), 1800);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  };

  const providerMeta = PROVIDER_DEFAULTS[settings.llm.provider];

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-6">
      <div className="w-full max-w-xl overflow-hidden rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
        <div className="flex items-center justify-between border-b border-slate-800 px-6 py-4">
          <div className="flex items-center gap-2">
            <SettingsIcon className="h-4 w-4 text-indigo-400" />
            <h2 className="text-base font-semibold text-white">
              CtxBaton Settings
            </h2>
          </div>
          <button
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 hover:bg-slate-800 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="max-h-[72vh] overflow-y-auto p-6 space-y-6 text-xs">
          {error && (
            <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-rose-300">
              {error}
            </div>
          )}

          {/* LLM Compression */}
          <div className="space-y-3">
            <div className="text-xs font-semibold uppercase tracking-wider text-slate-400">
              Smart Handoff LLM Compression
            </div>
            <p className="text-[11px] text-slate-500">
              Stored locally with 0600 permissions in Application Support. Used only when you click AI Compress.
            </p>

            <div>
              <label className="block text-slate-300 mb-1">Provider</label>
              <select
                value={settings.llm.provider}
                onChange={(e) =>
                  handleProviderChange(e.target.value as LlmProvider)
                }
                className="w-full rounded-lg border border-slate-800 bg-slate-950 px-3 py-2 text-slate-200 focus:border-indigo-500 focus:outline-none"
              >
                {(Object.keys(PROVIDER_DEFAULTS) as LlmProvider[]).map((k) => (
                  <option key={k} value={k}>
                    {PROVIDER_DEFAULTS[k].label}
                  </option>
                ))}
              </select>
            </div>

            {settings.llm.provider !== "none" && (
              <>
                <div className="grid grid-cols-2 gap-3">
                  <div>
                    <label className="block text-slate-300 mb-1">Model</label>
                    <input
                      type="text"
                      value={settings.llm.model}
                      onChange={(e) =>
                        setSettings((p) => ({
                          ...p,
                          llm: { ...p.llm, model: e.target.value },
                        }))
                      }
                      placeholder={providerMeta.model}
                      className="w-full rounded-lg border border-slate-800 bg-slate-950 px-3 py-2 font-mono text-slate-200 focus:border-indigo-500 focus:outline-none"
                    />
                  </div>
                  <div>
                    <label className="block text-slate-300 mb-1">
                      Base URL
                    </label>
                    <input
                      type="text"
                      value={settings.llm.base_url}
                      onChange={(e) =>
                        setSettings((p) => ({
                          ...p,
                          llm: { ...p.llm, base_url: e.target.value },
                        }))
                      }
                      placeholder={providerMeta.baseUrl}
                      className="w-full rounded-lg border border-slate-800 bg-slate-950 px-3 py-2 font-mono text-slate-200 focus:border-indigo-500 focus:outline-none"
                    />
                  </div>
                </div>

                {providerMeta.needsKey && (
                  <div>
                    <label className="block text-slate-300 mb-1">API Key</label>
                    <input
                      type="password"
                      value={settings.llm.api_key}
                      onChange={(e) =>
                        setSettings((p) => ({
                          ...p,
                          llm: { ...p.llm, api_key: e.target.value },
                        }))
                      }
                      placeholder="sk-..."
                      className="w-full rounded-lg border border-slate-800 bg-slate-950 px-3 py-2 font-mono text-slate-200 focus:border-indigo-500 focus:outline-none"
                    />
                  </div>
                )}
              </>
            )}
          </div>

          {/* Launcher */}
          <div className="space-y-3 border-t border-slate-800 pt-5">
            <div className="text-xs font-semibold uppercase tracking-wider text-slate-400">
              One-Click Launcher
            </div>

            <div>
              <label className="block text-slate-300 mb-1">
                macOS Terminal for Claude Code / Codex
              </label>
              <select
                value={settings.launcher.terminal}
                onChange={(e) =>
                  setSettings((p) => ({
                    ...p,
                    launcher: {
                      ...p.launcher,
                      terminal: e.target.value as TerminalPreference,
                    },
                  }))
                }
                className="w-full rounded-lg border border-slate-800 bg-slate-950 px-3 py-2 text-slate-200 focus:border-indigo-500 focus:outline-none"
              >
                <option value="auto">Auto (iTerm2 if installed, else Terminal)</option>
                <option value="iterm">iTerm2</option>
                <option value="terminal">Apple Terminal</option>
              </select>
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="block text-slate-300 mb-1">
                  Antigravity LS Address (Optional)
                </label>
                <input
                  type="text"
                  value={settings.launcher.antigravity_ls_address}
                  onChange={(e) =>
                    setSettings((p) => ({
                      ...p,
                      launcher: {
                        ...p.launcher,
                        antigravity_ls_address: e.target.value,
                      },
                    }))
                  }
                  placeholder="127.0.0.1:xxxxx (or env)"
                  className="w-full rounded-lg border border-slate-800 bg-slate-950 px-3 py-2 font-mono text-slate-200 focus:border-indigo-500 focus:outline-none"
                />
              </div>
              <div>
                <label className="block text-slate-300 mb-1">
                  Antigravity CSRF Token (Optional)
                </label>
                <input
                  type="password"
                  value={settings.launcher.antigravity_csrf_token}
                  onChange={(e) =>
                    setSettings((p) => ({
                      ...p,
                      launcher: {
                        ...p.launcher,
                        antigravity_csrf_token: e.target.value,
                      },
                    }))
                  }
                  placeholder="from env or LS"
                  className="w-full rounded-lg border border-slate-800 bg-slate-950 px-3 py-2 font-mono text-slate-200 focus:border-indigo-500 focus:outline-none"
                />
              </div>
            </div>
          </div>
        </div>

        <div className="flex items-center justify-end gap-2 border-t border-slate-800 bg-slate-950/60 px-6 py-3">
          <button
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-xs font-medium text-slate-300 hover:bg-slate-700"
          >
            Close
          </button>
          <button
            onClick={handleSave}
            disabled={saving}
            className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-500 px-4 py-2 text-xs font-medium text-white hover:bg-indigo-400 disabled:opacity-50"
          >
            {saved ? (
              <>
                <Check className="h-3.5 w-3.5" /> Saved
              </>
            ) : (
              <>
                <Save className="h-3.5 w-3.5" /> Save Settings
              </>
            )}
          </button>
        </div>
      </div>
    </div>
  );
}

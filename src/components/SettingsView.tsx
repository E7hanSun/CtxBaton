import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ArrowLeft, Check, Download, RefreshCw, Save } from "lucide-react";
import { api } from "../lib/api";
import { isMacOS } from "../lib/platform";
import { useI18n, type Locale } from "../i18n";
import type { ThemeMode } from "../lib/theme";
import type {
  AntigravityLaunchMode,
  AppSettings,
  ClaudeLaunchMode,
  CodexLaunchMode,
  LlmProvider,
  TerminalPreference,
  UpdateInfo,
  UpdateProgressEvent,
} from "../types/ucf";

interface SettingsViewProps {
  theme: ThemeMode;
  onThemeChange: (mode: ThemeMode) => void;
  onBack: () => void;
  autoCheckUpdateTick?: number;
}

const PROVIDER_DEFAULTS: Record<
  LlmProvider,
  { baseUrl: string; model: string; needsKey: boolean }
> = {
  none: { baseUrl: "", model: "", needsKey: false },
  openai_compatible: {
    baseUrl: "https://api.openai.com/v1",
    model: "gpt-4o-mini",
    needsKey: true,
  },
  anthropic: {
    baseUrl: "https://api.anthropic.com",
    model: "claude-3-5-haiku-latest",
    needsKey: true,
  },
  gemini: {
    baseUrl: "https://generativelanguage.googleapis.com/v1beta",
    model: "gemini-2.5-flash",
    needsKey: true,
  },
  ollama: {
    baseUrl: "http://127.0.0.1:11434",
    model: "qwen2.5-coder:7b",
    needsKey: false,
  },
};

export function SettingsView({
  theme,
  onThemeChange,
  onBack,
  autoCheckUpdateTick = 0,
}: SettingsViewProps) {
  const { locale, setLocale, t } = useI18n();
  const [settings, setSettings] = useState<AppSettings>({
    llm: { provider: "none", base_url: "", api_key: "", model: "" },
    launcher: {
      terminal: "auto",
      claude_launch_mode: "auto",
      codex_launch_mode: "auto",
      antigravity_launch_mode: "desktop_app",
      antigravity_ls_address: "",
      antigravity_csrf_token: "",
    },
  });
  const [autostart, setAutostart] = useState(false);
  const [appVersion, setAppVersion] = useState("0.1.0");
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgressEvent | null>(
    null
  );
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .getSettings()
      .then(setSettings)
      .catch((e) => setError(String(e)));
    api
      .getAutostartEnabled()
      .then(setAutostart)
      .catch(() => {});
    api
      .getAppVersion()
      .then(setAppVersion)
      .catch(() => {});
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<UpdateProgressEvent>("ctxbaton://update-progress", (event) => {
      setUpdateProgress(event.payload);
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unlisten?.();
    };
  }, []);

  const handleCheckUpdates = useCallback(async () => {
    setCheckingUpdate(true);
    setUpdateError(null);
    try {
      const info = await api.checkForUpdates();
      setUpdateInfo(info);
      setAppVersion(info.current_version);
    } catch (e) {
      setUpdateError(String(e));
    } finally {
      setCheckingUpdate(false);
    }
  }, []);

  useEffect(() => {
    if (autoCheckUpdateTick > 0) {
      handleCheckUpdates();
    }
  }, [autoCheckUpdateTick, handleCheckUpdates]);

  const handleInstallUpdate = async () => {
    setInstallingUpdate(true);
    setUpdateError(null);
    setUpdateProgress({
      stage: "downloading",
      downloaded_bytes: 0,
      total_bytes: null,
      percent: 0,
    });
    try {
      await api.installUpdate();
    } catch (e) {
      setUpdateError(String(e));
      setInstallingUpdate(false);
    }
  };

  const handleToggleAutostart = async () => {
    const next = !autostart;
    try {
      const actual = await api.setAutostartEnabled(next);
      setAutostart(actual);
    } catch (e) {
      setError(String(e));
    }
  };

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
      setTimeout(() => setSaved(false), 1600);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  };

  const providerMeta = PROVIDER_DEFAULTS[settings.llm.provider];

  return (
    <div className="flex flex-1 flex-col overflow-hidden bg-[var(--bg)] select-text">
      {/* Header */}
      <div className="flex items-center justify-between border-b border-[var(--separator)] px-6 py-3.5">
        <div className="flex items-center gap-3">
          <button
            onClick={onBack}
            className="inline-flex items-center gap-1 rounded-[7px] border border-[var(--separator)] bg-[var(--bg-2)] px-2.5 py-1 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)]"
          >
            <ArrowLeft className="h-3.5 w-3.5" />
            {t("back")}
          </button>
          <div>
            <h2 className="text-[14px] font-semibold text-[var(--label)]">
              {t("settingsTitle")}
            </h2>
            <p className="text-[11.5px] text-[var(--label-2)]">
              {t("settingsSubtitle")}
            </p>
          </div>
        </div>

        <button
          onClick={handleSave}
          disabled={saving}
          className="inline-flex items-center gap-1.5 rounded-[8px] bg-[var(--accent-fill)] px-3.5 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50"
        >
          {saved ? (
            <>
              <Check className="h-3.5 w-3.5" />
              {t("saved")}
            </>
          ) : (
            <>
              <Save className="h-3.5 w-3.5" />
              {t("saveSettings")}
            </>
          )}
        </button>
      </div>

      {/* Apple Grouped Settings Form */}
      <div className="flex-1 overflow-y-auto px-6 py-5">
        <div className="mx-auto max-w-2xl space-y-5 text-[12.5px]">
          {error && (
            <div className="rounded-[9px] border border-[var(--red)]/30 bg-[var(--red)]/10 px-3 py-2 text-[var(--red)]">
              {error}
            </div>
          )}

          {/* Appearance & Language */}
          <section className="space-y-2">
            <h3 className="text-[11.5px] font-semibold text-[var(--label-2)]">
              {t("appearanceSection")}
            </h3>
            <div className="rounded-[12px] border border-[var(--separator)] bg-[var(--bg-2)] divide-y divide-[var(--separator)]">
              <div className="flex items-center justify-between px-4 py-3">
                <span className="text-[var(--label)]">{t("themeLabel")}</span>
                <div className="inline-flex rounded-lg bg-[var(--fill-2)] p-0.5 text-[12px]">
                  {(
                    [
                      { id: "system", label: t("themeSystem") },
                      { id: "light", label: t("themeLight") },
                      { id: "dark", label: t("themeDark") },
                    ] as { id: ThemeMode; label: string }[]
                  ).map((item) => (
                    <button
                      key={item.id}
                      onClick={() => onThemeChange(item.id)}
                      className={`rounded-[6px] px-2.5 py-1 font-medium transition ${
                        theme === item.id
                          ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                          : "text-[var(--label-2)] hover:text-[var(--label)]"
                      }`}
                    >
                      {item.label}
                    </button>
                  ))}
                </div>
              </div>

              <div className="flex items-center justify-between px-4 py-3">
                <span className="text-[var(--label)]">{t("langLabel")}</span>
                <div className="inline-flex rounded-lg bg-[var(--fill-2)] p-0.5 text-[12px]">
                  {(
                    [
                      { id: "zh-Hans", label: "简体中文" },
                      { id: "en", label: "English" },
                    ] as { id: Locale; label: string }[]
                  ).map((item) => (
                    <button
                      key={item.id}
                      onClick={() => setLocale(item.id)}
                      className={`rounded-[6px] px-2.5 py-1 font-medium transition ${
                        locale === item.id
                          ? "bg-[var(--bg-elevated)] text-[var(--label)] shadow-xs"
                          : "text-[var(--label-2)] hover:text-[var(--label)]"
                      }`}
                    >
                      {item.label}
                    </button>
                  ))}
                </div>
              </div>

              <div className="flex items-center justify-between gap-4 px-4 py-3">
                <div>
                  <div className="text-[var(--label)]">{t("autostartLabel")}</div>
                  <div className="text-[11px] text-[var(--label-3)] mt-0.5">
                    {isMacOS() ? t("autostartHint") : t("autostartHintWin")}
                  </div>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={autostart}
                  onClick={handleToggleAutostart}
                  className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors ${
                    autostart ? "bg-[var(--green)]" : "bg-[var(--fill)]"
                  }`}
                >
                  <span
                    className={`inline-block h-5 w-5 rounded-full bg-white shadow-sm transition-transform ${
                      autostart ? "translate-x-[22px]" : "translate-x-[2px]"
                    }`}
                  />
                </button>
              </div>
            </div>
          </section>

          {/* LLM */}
          <section className="space-y-2">
            <h3 className="text-[11.5px] font-semibold text-[var(--label-2)]">
              {t("llmSection")}
            </h3>
            <div className="rounded-[12px] border border-[var(--separator)] bg-[var(--bg-2)] p-4 space-y-3">
              <div>
                <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                  {t("providerLabel")}
                </label>
                <select
                  value={settings.llm.provider}
                  onChange={(e) =>
                    handleProviderChange(e.target.value as LlmProvider)
                  }
                  className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-2 text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                >
                  <option value="none">{t("providerNone")}</option>
                  <option value="openai_compatible">{t("providerOpenai")}</option>
                  <option value="anthropic">{t("providerAnthropic")}</option>
                  <option value="gemini">{t("providerGemini")}</option>
                  <option value="ollama">{t("providerOllama")}</option>
                </select>
              </div>

              {settings.llm.provider !== "none" && (
                <>
                  <div className="grid grid-cols-2 gap-3">
                    <div>
                      <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                        {t("modelLabel")}
                      </label>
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
                        className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-1.5 font-mono text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                      />
                    </div>
                    <div>
                      <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                        {t("baseUrlLabel")}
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
                        className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-1.5 font-mono text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                      />
                    </div>
                  </div>

                  {providerMeta.needsKey && (
                    <div>
                      <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                        {t("apiKeyLabel")}
                      </label>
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
                        className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-1.5 font-mono text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                      />
                    </div>
                  )}
                </>
              )}
            </div>
          </section>

          {/* Launcher */}
          <section className="space-y-2">
            <h3 className="text-[11.5px] font-semibold text-[var(--label-2)]">
              {t("launcherSection")}
            </h3>
            <div className="rounded-[12px] border border-[var(--separator)] bg-[var(--bg-2)] p-4 space-y-3">
              <div>
                <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                  {t("claudeModeLabel")}
                </label>
                <select
                  value={settings.launcher.claude_launch_mode}
                  onChange={(e) =>
                    setSettings((p) => ({
                      ...p,
                      launcher: {
                        ...p.launcher,
                        claude_launch_mode: e.target.value as ClaudeLaunchMode,
                      },
                    }))
                  }
                  className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-2 text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                >
                  <option value="auto">{t("claudeModeAuto")}</option>
                  <option value="desktop_app">{t("claudeModeDesktop")}</option>
                  <option value="terminal_cli">{t("claudeModeCli")}</option>
                </select>
              </div>

              <div>
                <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                  {t("codexModeLabel")}
                </label>
                <select
                  value={settings.launcher.codex_launch_mode}
                  onChange={(e) =>
                    setSettings((p) => ({
                      ...p,
                      launcher: {
                        ...p.launcher,
                        codex_launch_mode: e.target.value as CodexLaunchMode,
                      },
                    }))
                  }
                  className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-2 text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                >
                  <option value="auto">{t("codexModeAuto")}</option>
                  <option value="desktop_app">{t("codexModeDesktop")}</option>
                  <option value="terminal_cli">{t("codexModeCli")}</option>
                </select>
              </div>

              <div>
                <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                  {t("agyModeLabel")}
                </label>
                <select
                  value={settings.launcher.antigravity_launch_mode}
                  onChange={(e) =>
                    setSettings((p) => ({
                      ...p,
                      launcher: {
                        ...p.launcher,
                        antigravity_launch_mode: e.target
                          .value as AntigravityLaunchMode,
                      },
                    }))
                  }
                  className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-2 text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                >
                  <option value="desktop_app">{t("agyModeDesktop")}</option>
                  <option value="terminal_cli">{t("agyModeCli")}</option>
                </select>
              </div>

              {isMacOS() && (
                <div>
                  <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                    {t("terminalLabel")}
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
                    className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-2 text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                  >
                    <option value="auto">{t("terminalAuto")}</option>
                    <option value="iterm">{t("terminalIterm")}</option>
                    <option value="terminal">{t("terminalApple")}</option>
                  </select>
                </div>
              )}

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                    {t("agyLsAddr")}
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
                    placeholder="127.0.0.1:xxxxx"
                    className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-1.5 font-mono text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                  />
                </div>
                <div>
                  <label className="block text-[11.5px] text-[var(--label-2)] mb-1">
                    {t("agyCsrf")}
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
                    placeholder="csrf-token"
                    className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-1.5 font-mono text-[12px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                  />
                </div>
              </div>
            </div>
          </section>

          {/* Software Update (OTA) */}
          <section className="space-y-2">
            <h3 className="text-[11.5px] font-semibold text-[var(--label-2)]">
              {t("updateSection")}
            </h3>
            <div className="rounded-[12px] border border-[var(--separator)] bg-[var(--bg-2)] p-4 space-y-3">
              <div className="flex items-center justify-between gap-4">
                <div>
                  <div className="flex items-center gap-2 text-[var(--label)]">
                    <span>{t("currentVersionLabel")}</span>
                    <span className="rounded-md bg-[var(--fill-2)] px-1.5 py-0.5 font-mono text-[11px] text-[var(--label-2)]">
                      v{appVersion}
                    </span>
                    {updateInfo && !updateInfo.available && (
                      <span className="inline-flex items-center gap-1 rounded-md bg-[var(--green)]/12 px-2 py-0.5 text-[11px] font-medium text-[var(--green)]">
                        <Check className="h-3 w-3" />
                        {t("upToDate")}
                      </span>
                    )}
                    {updateInfo?.available && updateInfo.version && (
                      <span className="rounded-md bg-[var(--accent)]/12 px-2 py-0.5 text-[11px] font-medium text-[var(--accent-text)]">
                        {t("updateAvailable", { version: updateInfo.version })}
                      </span>
                    )}
                  </div>
                  <div className="text-[11px] text-[var(--label-3)] mt-0.5">
                    {t("updateHint")}
                  </div>
                </div>

                <div className="flex items-center gap-2 shrink-0">
                  {updateInfo?.available && (
                    <button
                      type="button"
                      onClick={handleInstallUpdate}
                      disabled={installingUpdate}
                      className="inline-flex items-center gap-1.5 rounded-[8px] bg-[var(--accent-fill)] px-3 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50"
                    >
                      <Download className="h-3.5 w-3.5" />
                      {t("installUpdateBtn")}
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={handleCheckUpdates}
                    disabled={checkingUpdate || installingUpdate}
                    className="inline-flex items-center gap-1.5 rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-1.5 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)] disabled:opacity-50"
                  >
                    <RefreshCw
                      className={`h-3.5 w-3.5 ${checkingUpdate ? "animate-spin" : ""}`}
                    />
                    {checkingUpdate ? t("checkingUpdates") : t("checkUpdatesBtn")}
                  </button>
                </div>
              </div>

              {updateInfo?.available && updateInfo.body && (
                <div className="rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-2 text-[11.5px] text-[var(--label-2)] whitespace-pre-wrap max-h-36 overflow-y-auto">
                  {updateInfo.body}
                </div>
              )}

              {installingUpdate && updateProgress && (
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between text-[11.5px] text-[var(--label-2)]">
                    <span>
                      {updateProgress.stage === "installing"
                        ? t("installingUpdate")
                        : updateProgress.stage === "restarting"
                          ? t("restartingApp")
                          : t("downloadingUpdate")}
                    </span>
                    {updateProgress.percent !== null && (
                      <span className="font-mono">{updateProgress.percent}%</span>
                    )}
                  </div>
                  <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--fill-2)]">
                    <div
                      className="h-full rounded-full bg-[var(--accent-fill)] transition-all duration-200"
                      style={{ width: `${updateProgress.percent ?? 20}%` }}
                    />
                  </div>
                </div>
              )}

              {updateError && (
                <div className="rounded-[8px] border border-[var(--red)]/30 bg-[var(--red)]/10 px-3 py-2 text-[11.5px] text-[var(--red)]">
                  {updateError}
                </div>
              )}
            </div>
          </section>
        </div>
      </div>
    </div>
  );
}

import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  ArrowDownCircle,
  ArrowLeft,
  Check,
  ChevronDown,
  ChevronRight,
  Download,
  Paintbrush,
  Plug,
  RefreshCw,
  Save,
  Settings as SettingsIcon,
  Sparkles,
} from "lucide-react";
import { api } from "../lib/api";
import { isMacOS } from "../lib/platform";
import { useI18n, type Locale } from "../i18n";
import { CtxBatonMark, IdeBrandIcon } from "./BrandIcons";
import type { ThemeMode } from "../lib/theme";
import type {
  AntigravityLaunchMode,
  AppSettings,
  ClaudeLaunchMode,
  CodexLaunchMode,
  DetectedIde,
  LlmProvider,
  SourceTool,
  TerminalPreference,
  UpdateInfo,
  UpdateProgressEvent,
} from "../types/ucf";

type SettingsSection = "tools" | "model" | "appearance" | "general" | "updates";

interface SettingsViewProps {
  theme: ThemeMode;
  onThemeChange: (mode: ThemeMode) => void;
  onBack: () => void;
  detectedIdes: DetectedIde[];
  onIdesChanged: () => void;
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

function shortToolName(tool: SourceTool): string {
  if (tool === "claude_code") return "Claude";
  if (tool === "codex") return "Codex";
  return "Antigravity";
}

export function SettingsView({
  theme,
  onThemeChange,
  onBack,
  detectedIdes,
  onIdesChanged,
  autoCheckUpdateTick = 0,
}: SettingsViewProps) {
  const { locale, setLocale, t } = useI18n();
  const [section, setSection] = useState<SettingsSection>("tools");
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
    tool_overrides: {},
  });
  const [autostart, setAutostart] = useState(false);
  const [appVersion, setAppVersion] = useState("0.1.0");
  const [rescanning, setRescanning] = useState(false);
  const [showAgyApi, setShowAgyApi] = useState(false);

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
      .then((s) =>
        setSettings({
          ...s,
          tool_overrides: s.tool_overrides ?? {},
        })
      )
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

  const persistSettings = useCallback(
    async (next: AppSettings, refreshTools = false) => {
      setSettings(next);
      setError(null);
      try {
        await api.saveSettings(next);
        if (refreshTools) onIdesChanged();
      } catch (e) {
        setError(String(e));
      }
    },
    [onIdesChanged]
  );

  const handleToggleIde = async (ide: DetectedIde) => {
    const nextEnabled = !ide.enabled;
    const next: AppSettings = {
      ...settings,
      tool_overrides: {
        ...settings.tool_overrides,
        [ide.tool]: nextEnabled,
      },
    };
    await persistSettings(next, true);
  };

  const handleOpenIde = async (tool: SourceTool) => {
    setError(null);
    try {
      await api.openIdeApp(tool);
    } catch (e) {
      setError(String(e));
    }
  };

  const handleRescan = async () => {
    setRescanning(true);
    try {
      await onIdesChanged();
    } finally {
      setTimeout(() => setRescanning(false), 300);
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

  const handleSaveForm = async () => {
    setSaving(true);
    setError(null);
    try {
      await api.saveSettings(settings);
      setSaved(true);
      setTimeout(() => setSaved(false), 1500);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  };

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
      setSection("updates");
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

  const enabledCount = detectedIdes.filter((d) => d.enabled).length;
  const detectedList = detectedIdes.filter((d) => d.detected);
  const undetectedList = detectedIdes.filter((d) => !d.detected);
  const providerMeta = PROVIDER_DEFAULTS[settings.llm.provider];

  const sidebarItems: {
    id: SettingsSection;
    label: string;
    icon: typeof Plug;
    badge?: number;
  }[] = [
    { id: "tools", label: t("navTools"), icon: Plug, badge: enabledCount },
    { id: "model", label: t("navModel"), icon: Sparkles },
    { id: "appearance", label: t("navAppearance"), icon: Paintbrush },
    { id: "general", label: t("navGeneral"), icon: SettingsIcon },
    { id: "updates", label: t("navUpdates"), icon: ArrowDownCircle },
  ];

  const sectionTitle =
    sidebarItems.find((i) => i.id === section)?.label ?? t("settingsTitle");

  const renderIdeRow = (ide: DetectedIde) => {
    const shortName = shortToolName(ide.tool);
    const statusParts: string[] = [];
    if (ide.desktop_app_installed) statusParts.push(t("statusDesktop"));
    if (ide.cli_installed) statusParts.push(t("statusCli"));
    if (ide.session_count > 0) {
      statusParts.push(t("sessionsCount", { n: ide.session_count }));
    }
    const statusLine =
      statusParts.length > 0 ? statusParts.join(" · ") : t("statusNotInstalled");

    return (
      <div key={ide.tool} className="px-5 py-4 space-y-2.5">
        {/* Top bar: monochrome icon + title | Open pill + green switch */}
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <IdeBrandIcon
              tool={ide.tool}
              size={19}
              monochrome
              className="shrink-0"
            />
            <span className="text-[14.5px] font-semibold tracking-[-0.01em] text-[var(--label)] truncate">
              {shortName}
            </span>
          </div>

          <div className="flex items-center gap-2.5 shrink-0">
            {(ide.desktop_app_installed || ide.detected) && (
              <button
                type="button"
                onClick={() => handleOpenIde(ide.tool)}
                className="rounded-full border border-[var(--separator)] bg-[var(--bg-elevated)] px-3 py-1 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)] transition"
              >
                {t("openIdeBtn", { name: shortName })}
              </button>
            )}
            <button
              type="button"
              role="switch"
              aria-checked={ide.enabled}
              onClick={() => handleToggleIde(ide)}
              className={`relative inline-flex h-[24px] w-[42px] shrink-0 items-center rounded-full transition-colors ${
                ide.enabled ? "bg-[var(--switch-on)]" : "bg-[var(--fill)]"
              }`}
            >
              <span
                className={`inline-block h-[20px] w-[20px] rounded-full bg-white shadow-sm transition-transform ${
                  ide.enabled ? "translate-x-[20px]" : "translate-x-[2px]"
                }`}
              />
            </button>
          </div>
        </div>

        {/* Detected environment summary */}
        <div className="pl-[29px] text-[12px] text-[var(--label-2)]">
          {statusLine}
        </div>

        {/* Inline per-IDE CtxBaton controls when enabled */}
        {ide.enabled && (
          <div className="pl-[29px] pt-1 space-y-2.5">
            <div className="flex items-center gap-5">
              <span className="w-[72px] shrink-0 text-[12.5px] text-[var(--label-2)]">
                {t("launchModeLabel")}
              </span>
              {ide.tool === "claude_code" && (
                <select
                  value={settings.launcher.claude_launch_mode}
                  onChange={(e) =>
                    persistSettings({
                      ...settings,
                      launcher: {
                        ...settings.launcher,
                        claude_launch_mode: e.target.value as ClaudeLaunchMode,
                      },
                    })
                  }
                  className="rounded-[7px] border border-[var(--separator)] bg-[var(--bg-elevated)] px-2.5 py-1 text-[12.5px] font-medium text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                >
                  <option value="auto">{t("claudeModeAuto")}</option>
                  <option value="desktop_app">{t("claudeModeDesktop")}</option>
                  <option value="terminal_cli">{t("claudeModeCli")}</option>
                </select>
              )}
              {ide.tool === "codex" && (
                <select
                  value={settings.launcher.codex_launch_mode}
                  onChange={(e) =>
                    persistSettings({
                      ...settings,
                      launcher: {
                        ...settings.launcher,
                        codex_launch_mode: e.target.value as CodexLaunchMode,
                      },
                    })
                  }
                  className="rounded-[7px] border border-[var(--separator)] bg-[var(--bg-elevated)] px-2.5 py-1 text-[12.5px] font-medium text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                >
                  <option value="auto">{t("codexModeAuto")}</option>
                  <option value="desktop_app">{t("codexModeDesktop")}</option>
                  <option value="terminal_cli">{t("codexModeCli")}</option>
                </select>
              )}
              {ide.tool === "antigravity" && (
                <select
                  value={settings.launcher.antigravity_launch_mode}
                  onChange={(e) =>
                    persistSettings({
                      ...settings,
                      launcher: {
                        ...settings.launcher,
                        antigravity_launch_mode: e.target
                          .value as AntigravityLaunchMode,
                      },
                    })
                  }
                  className="rounded-[7px] border border-[var(--separator)] bg-[var(--bg-elevated)] px-2.5 py-1 text-[12.5px] font-medium text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                >
                  <option value="desktop_app">{t("agyModeDesktop")}</option>
                  <option value="terminal_cli">{t("agyModeCli")}</option>
                </select>
              )}
            </div>

            {ide.tool === "antigravity" && (
              <div className="space-y-2">
                <button
                  type="button"
                  onClick={() => setShowAgyApi((v) => !v)}
                  className="inline-flex items-center gap-1 text-[12px] text-[var(--label-2)] hover:text-[var(--label)]"
                >
                  {showAgyApi ? (
                    <ChevronDown className="h-3.5 w-3.5" />
                  ) : (
                    <ChevronRight className="h-3.5 w-3.5" />
                  )}
                  {t("localApiLabel")}
                </button>
                {showAgyApi && (
                  <div className="grid grid-cols-2 gap-2.5 pt-0.5">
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
                      onBlur={() => persistSettings(settings)}
                      placeholder="127.0.0.1:xxxxx"
                      className="rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1.5 font-mono text-[12px] text-[var(--label)] placeholder:text-[var(--placeholder)] focus:border-[var(--accent)] focus:outline-none"
                    />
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
                      onBlur={() => persistSettings(settings)}
                      placeholder="CSRF token"
                      className="rounded-[7px] border border-[var(--separator)] bg-[var(--bg)] px-2.5 py-1.5 font-mono text-[12px] text-[var(--label)] placeholder:text-[var(--placeholder)] focus:border-[var(--accent)] focus:outline-none"
                    />
                  </div>
                )}
              </div>
            )}
          </div>
        )}
      </div>
    );
  };

  return (
    <div className="flex flex-1 overflow-hidden bg-[var(--bg)] select-text">
      {/* Left Split Sidebar (Codenotch / macOS Settings style) */}
      <aside className="flex w-[224px] shrink-0 flex-col border-r border-[var(--separator)] bg-[var(--bg-sidebar)] select-none">
        <div className="flex items-center justify-between px-3.5 py-3">
          <div className="flex items-center gap-2 text-[13.5px] font-semibold tracking-[-0.01em] text-[var(--label)]">
            <CtxBatonMark size={17} />
            <span>CtxBaton</span>
          </div>
          <button
            type="button"
            onClick={onBack}
            title={t("back")}
            className="inline-flex h-7 w-7 items-center justify-center rounded-[7px] text-[var(--label-2)] hover:bg-[var(--bg-hover)] hover:text-[var(--label)] transition"
          >
            <ArrowLeft className="h-3.5 w-3.5" />
          </button>
        </div>

        <nav className="flex-1 overflow-y-auto px-2.5 py-1 space-y-0.5">
          {sidebarItems.map((item) => {
            const Icon = item.icon;
            const active = section === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setSection(item.id)}
                className={`flex w-full items-center justify-between rounded-[8px] px-2.5 py-2 text-[13px] transition ${
                  active
                    ? "bg-[var(--bg-selected-neutral)] text-[var(--label)] font-semibold"
                    : "text-[var(--label-2)] font-medium hover:bg-[var(--bg-hover)] hover:text-[var(--label)]"
                }`}
              >
                <span className="flex items-center gap-2.5 min-w-0">
                  <Icon
                    className={`h-[15px] w-[15px] shrink-0 ${
                      active ? "text-[var(--label)]" : "text-[var(--label-2)]"
                    }`}
                  />
                  <span className="truncate">{item.label}</span>
                </span>
                {typeof item.badge === "number" && (
                  <span className="text-[11.5px] font-medium text-[var(--label-3)]">
                    {item.badge}
                  </span>
                )}
              </button>
            );
          })}
        </nav>

        <div className="border-t border-[var(--separator)] px-4 py-3 text-[11.5px] text-[var(--label-3)]">
          CtxBaton {appVersion}
        </div>
      </aside>

      {/* Right Content Pane */}
      <main className="flex flex-1 flex-col overflow-hidden bg-[var(--bg)]">
        <div className="flex items-center justify-between border-b border-[var(--separator)] px-7 py-4">
          <h2 className="text-[19px] font-bold tracking-[-0.02em] text-[var(--label)]">
            {sectionTitle}
          </h2>

          {section === "tools" && (
            <button
              type="button"
              onClick={handleRescan}
              disabled={rescanning}
              className="inline-flex items-center gap-1.5 rounded-full border border-[var(--separator)] bg-[var(--bg-elevated)] px-3 py-1 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)] disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${rescanning ? "animate-spin" : ""}`}
              />
              {t("rescanTools")}
            </button>
          )}

          {section === "model" && (
            <button
              type="button"
              onClick={handleSaveForm}
              disabled={saving}
              className="inline-flex items-center gap-1.5 rounded-[8px] bg-[var(--accent-fill)] px-3.5 py-1.5 text-[12.5px] font-medium text-white hover:opacity-90 disabled:opacity-50"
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
          )}
        </div>

        <div className="flex-1 overflow-y-auto px-7 py-5">
          <div className="mx-auto max-w-2xl space-y-5 text-[13px]">
            {error && (
              <div className="rounded-[10px] border border-[var(--red)]/30 bg-[var(--red)]/10 px-3.5 py-2.5 text-[12.5px] text-[var(--red)]">
                {error}
              </div>
            )}

            {/* 1. Connected Tools */}
            {section === "tools" && (
              <>
                {detectedList.length > 0 && (
                  <section className="space-y-2">
                    <h3 className="text-[12.5px] font-semibold text-[var(--label-2)]">
                      {t("detectedToolsHeading")}
                    </h3>
                    <div className="rounded-[14px] border border-[var(--separator)] bg-[var(--bg-card)] divide-y divide-[var(--separator)]">
                      {detectedList.map(renderIdeRow)}
                    </div>
                  </section>
                )}

                {undetectedList.length > 0 && (
                  <section className="space-y-2">
                    <h3 className="text-[12.5px] font-semibold text-[var(--label-2)]">
                      {t("undetectedToolsHeading")}
                    </h3>
                    <div className="rounded-[14px] border border-[var(--separator)] bg-[var(--bg-card)] divide-y divide-[var(--separator)] opacity-85">
                      {undetectedList.map(renderIdeRow)}
                    </div>
                  </section>
                )}
              </>
            )}

            {/* 2. Summary Model */}
            {section === "model" && (
              <div className="rounded-[14px] border border-[var(--separator)] bg-[var(--bg-card)] p-5 space-y-4">
                <div>
                  <label className="block text-[12px] font-medium text-[var(--label-2)] mb-1.5">
                    {t("providerLabel")}
                  </label>
                  <select
                    value={settings.llm.provider}
                    onChange={(e) =>
                      handleProviderChange(e.target.value as LlmProvider)
                    }
                    className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-2 text-[13px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                  >
                    <option value="none">{t("providerNone")}</option>
                    <option value="openai_compatible">
                      {t("providerOpenai")}
                    </option>
                    <option value="anthropic">{t("providerAnthropic")}</option>
                    <option value="gemini">{t("providerGemini")}</option>
                    <option value="ollama">{t("providerOllama")}</option>
                  </select>
                </div>

                {settings.llm.provider !== "none" && (
                  <>
                    <div className="grid grid-cols-2 gap-3.5">
                      <div>
                        <label className="block text-[12px] font-medium text-[var(--label-2)] mb-1.5">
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
                          className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-1.5 font-mono text-[12.5px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                        />
                      </div>
                      <div>
                        <label className="block text-[12px] font-medium text-[var(--label-2)] mb-1.5">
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
                          className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-1.5 font-mono text-[12.5px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                        />
                      </div>
                    </div>

                    {providerMeta.needsKey && (
                      <div>
                        <label className="block text-[12px] font-medium text-[var(--label-2)] mb-1.5">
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
                          className="w-full rounded-[8px] border border-[var(--separator)] bg-[var(--bg)] px-3 py-1.5 font-mono text-[12.5px] text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                        />
                      </div>
                    )}
                  </>
                )}
              </div>
            )}

            {/* 3. Appearance & Language */}
            {section === "appearance" && (
              <div className="rounded-[14px] border border-[var(--separator)] bg-[var(--bg-card)] divide-y divide-[var(--separator)]">
                <div className="flex items-center justify-between px-5 py-3.5">
                  <span className="font-medium text-[var(--label)]">
                    {t("themeLabel")}
                  </span>
                  <div className="inline-flex rounded-[8px] bg-[var(--fill-2)] p-0.5 text-[12.5px]">
                    {(
                      [
                        { id: "system", label: t("themeSystem") },
                        { id: "light", label: t("themeLight") },
                        { id: "dark", label: t("themeDark") },
                      ] as { id: ThemeMode; label: string }[]
                    ).map((item) => (
                      <button
                        key={item.id}
                        type="button"
                        onClick={() => onThemeChange(item.id)}
                        className={`rounded-[6px] px-3 py-1 font-medium transition ${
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

                <div className="flex items-center justify-between px-5 py-3.5">
                  <span className="font-medium text-[var(--label)]">
                    {t("langLabel")}
                  </span>
                  <div className="inline-flex rounded-[8px] bg-[var(--fill-2)] p-0.5 text-[12.5px]">
                    {(
                      [
                        { id: "zh-Hans", label: "简体中文" },
                        { id: "en", label: "English" },
                      ] as { id: Locale; label: string }[]
                    ).map((item) => (
                      <button
                        key={item.id}
                        type="button"
                        onClick={() => setLocale(item.id)}
                        className={`rounded-[6px] px-3 py-1 font-medium transition ${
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
              </div>
            )}

            {/* 4. General */}
            {section === "general" && (
              <div className="rounded-[14px] border border-[var(--separator)] bg-[var(--bg-card)] divide-y divide-[var(--separator)]">
                <div className="flex items-center justify-between gap-4 px-5 py-3.5">
                  <span className="font-medium text-[var(--label)]">
                    {t("autostartLabel")}
                  </span>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={autostart}
                    onClick={handleToggleAutostart}
                    className={`relative inline-flex h-[24px] w-[42px] shrink-0 items-center rounded-full transition-colors ${
                      autostart ? "bg-[var(--switch-on)]" : "bg-[var(--fill)]"
                    }`}
                  >
                    <span
                      className={`inline-block h-[20px] w-[20px] rounded-full bg-white shadow-sm transition-transform ${
                        autostart ? "translate-x-[20px]" : "translate-x-[2px]"
                      }`}
                    />
                  </button>
                </div>

                {isMacOS() && (
                  <div className="flex items-center justify-between gap-4 px-5 py-3.5">
                    <span className="font-medium text-[var(--label)]">
                      {t("terminalLabel")}
                    </span>
                    <select
                      value={settings.launcher.terminal}
                      onChange={(e) =>
                        persistSettings({
                          ...settings,
                          launcher: {
                            ...settings.launcher,
                            terminal: e.target.value as TerminalPreference,
                          },
                        })
                      }
                      className="rounded-[7px] border border-[var(--separator)] bg-[var(--bg-elevated)] px-2.5 py-1 text-[12.5px] font-medium text-[var(--label)] focus:border-[var(--accent)] focus:outline-none"
                    >
                      <option value="auto">{t("terminalAuto")}</option>
                      <option value="iterm">{t("terminalIterm")}</option>
                      <option value="terminal">{t("terminalApple")}</option>
                    </select>
                  </div>
                )}
              </div>
            )}

            {/* 5. Software Update */}
            {section === "updates" && (
              <div className="rounded-[14px] border border-[var(--separator)] bg-[var(--bg-card)] p-5 space-y-3.5">
                <div className="flex items-center justify-between gap-4">
                  <div className="flex items-center gap-2.5 text-[var(--label)]">
                    <span className="font-medium">
                      {t("currentVersionLabel")}
                    </span>
                    <span className="rounded-md bg-[var(--fill-2)] px-2 py-0.5 font-mono text-[12px] text-[var(--label-2)]">
                      v{appVersion}
                    </span>
                    {updateInfo && !updateInfo.available && (
                      <span className="inline-flex items-center gap-1 rounded-md bg-[var(--green)]/12 px-2 py-0.5 text-[11.5px] font-medium text-[var(--green)]">
                        <Check className="h-3 w-3" />
                        {t("upToDate")}
                      </span>
                    )}
                    {updateInfo?.available && updateInfo.version && (
                      <span className="rounded-md bg-[var(--accent)]/12 px-2 py-0.5 text-[11.5px] font-medium text-[var(--accent-text)]">
                        {t("updateAvailable", { version: updateInfo.version })}
                      </span>
                    )}
                  </div>

                  <div className="flex items-center gap-2 shrink-0">
                    {updateInfo?.available && (
                      <button
                        type="button"
                        onClick={handleInstallUpdate}
                        disabled={installingUpdate}
                        className="inline-flex items-center gap-1.5 rounded-full bg-[var(--accent-fill)] px-3.5 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50"
                      >
                        <Download className="h-3.5 w-3.5" />
                        {t("installUpdateBtn")}
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={handleCheckUpdates}
                      disabled={checkingUpdate || installingUpdate}
                      className="inline-flex items-center gap-1.5 rounded-full border border-[var(--separator)] bg-[var(--bg-elevated)] px-3.5 py-1.5 text-[12px] font-medium text-[var(--label)] hover:bg-[var(--bg-hover)] disabled:opacity-50"
                    >
                      <RefreshCw
                        className={`h-3.5 w-3.5 ${checkingUpdate ? "animate-spin" : ""}`}
                      />
                      {checkingUpdate
                        ? t("checkingUpdates")
                        : t("checkUpdatesBtn")}
                    </button>
                  </div>
                </div>

                {updateInfo?.available && updateInfo.body && (
                  <div className="rounded-[10px] border border-[var(--separator)] bg-[var(--bg)] px-3.5 py-2.5 text-[12px] text-[var(--label-2)] whitespace-pre-wrap max-h-40 overflow-y-auto">
                    {updateInfo.body}
                  </div>
                )}

                {installingUpdate && updateProgress && (
                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between text-[12px] text-[var(--label-2)]">
                      <span>
                        {updateProgress.stage === "installing"
                          ? t("installingUpdate")
                          : updateProgress.stage === "restarting"
                            ? t("restartingApp")
                            : t("downloadingUpdate")}
                      </span>
                      {updateProgress.percent !== null && (
                        <span className="font-mono">
                          {updateProgress.percent}%
                        </span>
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
                  <div className="rounded-[9px] border border-[var(--red)]/30 bg-[var(--red)]/10 px-3 py-2 text-[12px] text-[var(--red)]">
                    {updateError}
                  </div>
                )}
              </div>
            )}
          </div>
        </div>
      </main>
    </div>
  );
}

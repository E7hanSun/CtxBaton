import { createContext, useContext } from "react";

export type Locale = "zh-Hans" | "en";

const STORAGE_KEY = "ctxbaton.locale";

export function detectInitialLocale(): Locale {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === "zh-Hans" || saved === "en") return saved;
  } catch {
    // ignore storage errors
  }
  if (typeof navigator !== "undefined") {
    const lang = navigator.language.toLowerCase();
    if (lang.startsWith("zh")) return "zh-Hans";
  }
  return "en";
}

export function persistLocale(locale: Locale) {
  try {
    localStorage.setItem(STORAGE_KEY, locale);
  } catch {
    // ignore
  }
  if (typeof document !== "undefined") {
    document.documentElement.lang = locale;
  }
}

export const MESSAGES = {
  "zh-Hans": {
    navRelay: "接力交接",
    navHistory: "历史搜索",
    navConfig: "配置同步",
    step1Title: "① 选一个要交接的会话",
    step2Title: "② 确认带走的上下文",
    step3Title: "③ 交给谁继续？",
    claudeLaunchDesc: "打开桌面端或终端",
    codexLaunchDesc: "新建会话并打开",
    agyLaunchDesc: "打开桌面端",
    viewTranscriptLink: "查看原始对话 →",
    sendToRelay: "去交接",
    advancedRawToggle: "高级：原生 --resume 直译",
    searchRelayPlaceholder: "搜索会话或仓库……",
    progressTitle: "正在交接上下文",
    progressDoneTitle: "交接完成",
    progressErrorTitle: "交接失败",
    progressStepPrepare: "准备交接包与目标目录",
    progressStepSeed: "向目标 Agent 注入上下文",
    progressStepOpen: "打开目标应用",
    doneBtn: "完成",
    closeBtn: "关闭",
    searchPlaceholder: "搜索会话、代码片段或报错信息……",
    allSources: "全部",
    allWorkspaces: "所有项目",
    scratchpad: "临时对话",
    noWorkspace: "未关联项目",
    sessionsCount: "{n} 条会话",
    liveStatus: "实时监听",
    indexing: "索引中",
    syncNow: "立即同步",
    settings: "设置",
    languageToggle: "EN",
    emptySessions: "未找到匹配的会话。",
    scanningSessions: "正在扫描本机会话……",
    selectSessionHint: "选择左侧会话以生成交接包",
    loadingDetail: "正在读取会话详情……",

    // History & Transcript
    transcriptTab: "完整对话",
    artifactsTab: "文档资产",
    noArtifacts: "无关联 Markdown 文档。",
    noEvents: "暂无可展示的对话记录。",
    showToolOutputs: "展开工具输出",
    toolsCollapsedSummary: "{n} 次工具调用",
    userRole: "你",
    assistantRole: "助手",
    justNow: "刚刚",
    minutesAgo: "{n} 分钟前",
    hoursAgo: "{n} 小时前",
    daysAgo: "{n} 天前",

    // Handoff
    includeGit: "附带 Git 快照",
    includeArtifacts: "附带文档资产",
    nextStepPlaceholder: "补充下一步指令（可选）",
    ruleDraft: "规则草稿",
    aiCompress: "AI 深度压缩",
    compressing: "压缩中……",
    approxTokens: "约 {n} tokens",
    redactedSecrets: "已隐去 {n} 处密钥",
    copied: "已复制",
    copyBrief: "复制交接包",
    launching: "拉起中……",

    // Raw transfer
    rawTokenWarning:
      "该会话约 {n} tokens，超过 3 万时更推荐 Smart Handoff；原生直译保留最近 60 轮对话。",
    translating: "直译中……",
    nativeExported: "已导出原生会话（{n} 轮）",
    nativeLaunched: "，并已在终端打开。",

    // Config Hub
    configHubTitle: "配置同步",
    workspaceLabel: "当前项目",
    rulesTab: "项目规则",
    mcpTab: "MCP 服务",
    inSync: "已同步",
    missing: "未创建",
    syncRules: "同步规则",
    discoveredMcp: "已发现的 MCP 服务",
    noMcpFound: "暂未发现 MCP 服务。",
    addOrSyncMcp: "新增或同步 MCP 服务",
    serverName: "服务名称",
    httpUrl: "HTTP 地址",
    stdioCmd: "启动命令",
    stdioArgs: "启动参数",
    syncTargets: "同步目标",
    syncMcpBtn: "同步 MCP",

    // Settings
    settingsTitle: "偏好设置",
    navTools: "已连接工具",
    navModel: "摘要模型",
    navAppearance: "外观",
    navGeneral: "通用",
    navUpdates: "软件更新",
    detectedToolsHeading: "已检测到",
    undetectedToolsHeading: "未检测到",
    rescanTools: "重新检测",
    openIdeBtn: "打开 {name}",
    statusDesktop: "桌面端",
    statusCli: "CLI",
    statusNotInstalled: "未安装",
    launchModeLabel: "启动方式",
    localApiLabel: "本地接口",
    appearanceSection: "外观与语言",
    themeLabel: "外观主题",
    themeSystem: "跟随系统",
    themeLight: "浅色",
    themeDark: "深色",
    langLabel: "界面语言",
    autostartLabel: "登录时自动启动",
    llmSection: "摘要模型",
    providerLabel: "模型提供方",
    providerNone: "仅本地规则",
    providerOpenai: "OpenAI 兼容接口",
    providerAnthropic: "Anthropic Claude",
    providerGemini: "Google Gemini",
    providerOllama: "Ollama（本地）",
    modelLabel: "模型名称",
    baseUrlLabel: "接口地址",
    apiKeyLabel: "API Key",
    launcherSection: "启动方式",
    terminalLabel: "默认终端",
    terminalAuto: "自动",
    terminalIterm: "iTerm2",
    terminalApple: "macOS 终端",
    claudeModeLabel: "Claude",
    claudeModeAuto: "自动",
    claudeModeDesktop: "桌面端",
    claudeModeCli: "终端 CLI",
    codexModeLabel: "Codex",
    codexModeAuto: "自动",
    codexModeDesktop: "桌面端",
    codexModeCli: "终端 CLI",
    agyModeLabel: "Antigravity",
    agyModeDesktop: "桌面端",
    agyModeCli: "终端 CLI",
    agyLsAddr: "Antigravity 接口地址",
    agyCsrf: "Antigravity CSRF 令牌",
    updateSection: "软件更新",
    currentVersionLabel: "当前版本",
    checkUpdatesBtn: "检查更新",
    checkingUpdates: "正在检查…",
    upToDate: "已是最新版本",
    updateAvailable: "发现新版本 v{version}",
    installUpdateBtn: "下载并重启",
    downloadingUpdate: "正在下载…",
    installingUpdate: "正在安装…",
    restartingApp: "正在重启…",
    saveSettings: "保存设置",
    saved: "已保存",
    back: "返回",
  },
  en: {
    navRelay: "Handoff",
    navHistory: "History",
    navConfig: "Config Sync",
    step1Title: "1. Pick a Session",
    step2Title: "2. Review Context",
    step3Title: "3. Send To",
    claudeLaunchDesc: "Open Desktop or CLI",
    codexLaunchDesc: "New thread & open",
    agyLaunchDesc: "Open Desktop",
    viewTranscriptLink: "View transcript →",
    sendToRelay: "Handoff",
    advancedRawToggle: "Advanced: Native --resume Transfer",
    searchRelayPlaceholder: "Filter sessions or repos…",
    progressTitle: "Handing Off",
    progressDoneTitle: "Handoff Complete",
    progressErrorTitle: "Handoff Failed",
    progressStepPrepare: "Prepare handoff brief & workspace",
    progressStepSeed: "Inject context into target agent",
    progressStepOpen: "Open target application",
    doneBtn: "Done",
    closeBtn: "Close",
    searchPlaceholder: "Search sessions, code snippets, or errors…",
    allSources: "All",
    allWorkspaces: "All Workspaces",
    scratchpad: "Scratchpad",
    noWorkspace: "No Workspace",
    sessionsCount: "{n} sessions",
    liveStatus: "Live",
    indexing: "Indexing",
    syncNow: "Sync",
    settings: "Settings",
    languageToggle: "中文",
    emptySessions: "No matching sessions.",
    scanningSessions: "Scanning sessions…",
    selectSessionHint: "Select a session to generate a handoff brief.",
    loadingDetail: "Loading session…",

    // History & Transcript
    transcriptTab: "Transcript",
    artifactsTab: "Artifacts",
    noArtifacts: "No Markdown artifacts found.",
    noEvents: "No conversation events available.",
    showToolOutputs: "Show tool outputs",
    toolsCollapsedSummary: "{n} tool calls",
    userRole: "You",
    assistantRole: "Assistant",
    justNow: "Just now",
    minutesAgo: "{n}m ago",
    hoursAgo: "{n}h ago",
    daysAgo: "{n}d ago",

    // Handoff
    includeGit: "Git Snapshot",
    includeArtifacts: "Artifacts",
    nextStepPlaceholder: "Next step instruction (optional)",
    ruleDraft: "Rule Draft",
    aiCompress: "AI Compress",
    compressing: "Compressing…",
    approxTokens: "~{n} tokens",
    redactedSecrets: "{n} secrets redacted",
    copied: "Copied",
    copyBrief: "Copy Brief",
    launching: "Opening…",

    // Raw transfer
    rawTokenWarning:
      "~{n} tokens (> 30k). Smart Handoff is cheaper; Raw Transfer keeps the latest 60 turns.",
    translating: "Translating…",
    nativeExported: "Exported native session ({n} turns)",
    nativeLaunched: " and opened in terminal.",

    // Config Hub
    configHubTitle: "Config Sync",
    workspaceLabel: "Workspace",
    rulesTab: "Project Rules",
    mcpTab: "MCP Servers",
    inSync: "In Sync",
    missing: "Missing",
    syncRules: "Sync Rules",
    discoveredMcp: "Discovered MCP Servers",
    noMcpFound: "No MCP servers detected.",
    addOrSyncMcp: "Add or Sync MCP Server",
    serverName: "Server Name",
    httpUrl: "HTTP URL",
    stdioCmd: "Command",
    stdioArgs: "Arguments",
    syncTargets: "Targets",
    syncMcpBtn: "Sync MCP",

    // Settings
    settingsTitle: "Settings",
    navTools: "Connected Tools",
    navModel: "Summary Model",
    navAppearance: "Appearance",
    navGeneral: "General",
    navUpdates: "Software Update",
    detectedToolsHeading: "Detected",
    undetectedToolsHeading: "Not Detected",
    rescanTools: "Rescan",
    openIdeBtn: "Open {name}",
    statusDesktop: "Desktop",
    statusCli: "CLI",
    statusNotInstalled: "Not installed",
    launchModeLabel: "Launch Mode",
    localApiLabel: "Local API",
    appearanceSection: "Appearance & Language",
    themeLabel: "Appearance",
    themeSystem: "System",
    themeLight: "Light",
    themeDark: "Dark",
    langLabel: "Language",
    autostartLabel: "Launch at Login",
    llmSection: "Summary Model",
    providerLabel: "Provider",
    providerNone: "Local Rules Only",
    providerOpenai: "OpenAI Compatible",
    providerAnthropic: "Anthropic Claude",
    providerGemini: "Google Gemini",
    providerOllama: "Ollama (Local)",
    modelLabel: "Model",
    baseUrlLabel: "Base URL",
    apiKeyLabel: "API Key",
    launcherSection: "Launch Mode",
    terminalLabel: "Terminal",
    terminalAuto: "Auto",
    terminalIterm: "iTerm2",
    terminalApple: "Apple Terminal",
    claudeModeLabel: "Claude",
    claudeModeAuto: "Auto",
    claudeModeDesktop: "Desktop App",
    claudeModeCli: "Terminal CLI",
    codexModeLabel: "Codex",
    codexModeAuto: "Auto",
    codexModeDesktop: "Desktop App",
    codexModeCli: "Terminal CLI",
    agyModeLabel: "Antigravity",
    agyModeDesktop: "Desktop App",
    agyModeCli: "Terminal CLI",
    agyLsAddr: "Antigravity LS Address",
    agyCsrf: "Antigravity CSRF Token",
    updateSection: "Software Update",
    currentVersionLabel: "Current Version",
    checkUpdatesBtn: "Check for Updates",
    checkingUpdates: "Checking…",
    upToDate: "Up to date",
    updateAvailable: "v{version} available",
    installUpdateBtn: "Download & Restart",
    downloadingUpdate: "Downloading…",
    installingUpdate: "Installing…",
    restartingApp: "Restarting…",
    saveSettings: "Save",
    saved: "Saved",
    back: "Back",
  },
} as const;

export type MessageKey = keyof (typeof MESSAGES)["en"];

export interface I18nContextValue {
  locale: Locale;
  setLocale: (l: Locale) => void;
  t: (key: MessageKey, vars?: Record<string, string | number>) => string;
}

export const I18nContext = createContext<I18nContextValue>({
  locale: "en",
  setLocale: () => {},
  t: (key) => MESSAGES.en[key],
});

export function createTranslator(locale: Locale) {
  return (key: MessageKey, vars?: Record<string, string | number>): string => {
    let text: string = MESSAGES[locale][key] ?? MESSAGES.en[key];
    if (vars) {
      for (const [k, v] of Object.entries(vars)) {
        text = text.replace(`{${k}}`, String(v));
      }
    }
    return text;
  };
}

export function useI18n() {
  return useContext(I18nContext);
}

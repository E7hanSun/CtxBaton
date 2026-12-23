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
    appName: "CtxBaton",
    navRelay: "接力交接",
    navHistory: "历史搜索",
    navConfig: "配置同步",
    step1Title: "① 选一个要交接的会话",
    step2Title: "② 确认带走的上下文",
    step3Title: "③ 交给谁继续？",
    step3Hint: "点一下即可写入交接包并自动打开目标工具：",
    claudeLaunchDesc: "唤起 Claude 桌面端（Code）并载入交接包",
    codexLaunchDesc: "自动在 Codex 桌面端创建带上下文的新会话并打开",
    agyLaunchDesc: "直接唤起 Antigravity 桌面端并载入交接包",
    viewTranscriptLink: "查看原始对话 →",
    sendToRelay: "去交接",
    advancedRawToggle: "高级：原生 --resume 直译",
    searchRelayPlaceholder: "搜索会话或仓库……",
    progressTitle: "正在交接上下文",
    progressDoneTitle: "交接完成",
    progressErrorTitle: "交接失败",
    progressStepPrepare: "准备交接包与目标目录",
    progressStepSeed: "向目标 Agent 注入上下文",
    progressStepOpen: "拉起并定位到目标应用",
    doneBtn: "完成",
    closeBtn: "关闭",
    searchPlaceholder: "搜索跨工具会话、代码片段或报错信息……",
    allSources: "全部",
    allWorkspaces: "所有项目",
    scratchpad: "临时对话",
    scratchpadTip: "未绑定代码仓库的临时会话（如 Documents/Codex、/tmp 等）",
    noWorkspace: "未关联项目",
    sessionsCount: "{n} 条会话",
    liveStatus: "实时监听",
    indexing: "索引中",
    syncNow: "立即同步",
    configHub: "配置同步",
    settings: "设置",
    languageToggle: "EN",
    emptySessions: "未找到匹配的会话。",
    scanningSessions: "正在扫描本机会话……",
    selectSessionHint: "使用 ↑ ↓ 浏览会话，按 Enter 直接交接",
    loadingDetail: "正在读取会话详情……",

    // Intelligence card & preview
    briefTab: "情报卡",
    transcriptTab: "完整对话",
    artifactsTab: "文档资产",
    handoffTab: "交接工坊",
    goalHeading: "初始诉求",
    activityHeading: "关键动作",
    recentHeading: "最新进展",
    artifactsHeading: "关联文档",
    noArtifacts: "此会话没有关联的 Markdown 文档资产。",
    noEvents: "此会话暂无可展示的对话记录。",
    editedFiles: "修改文件",
    commandsRun: "执行命令",
    errorsFound: "异常记录",
    showToolOutputs: "展开原始工具输出",
    toolsCollapsedSummary: "已执行 {n} 次工具调用",
    userRole: "你",
    assistantRole: "助手",
    archived: "已归档",
    justNow: "刚刚",
    minutesAgo: "{n} 分钟前",
    hoursAgo: "{n} 小时前",
    daysAgo: "{n} 天前",

    // Bottom command bar (Raycast style)
    handoffTo: "交接至",
    openStudio: "微调交接",
    launchSuccess: "已拉起目标工具",
    shortcutNavigate: "切换",
    shortcutHandoff: "微调",
    shortcutLaunch: "直达",

    // Handoff Studio (inline view)
    backToPreview: "返回预览",
    smartMode: "Smart Handoff 压缩",
    rawMode: "Raw Native 直译",
    targetIde: "目标工具",
    includeGit: "附带实时 Git 快照",
    includeArtifacts: "附带文档资产",
    nextStepPlaceholder: "可选：自定义第 5 节“下一步指令”，覆盖默认续写方向……",
    ruleDraft: "规则草稿",
    aiCompress: "AI 深度压缩",
    compressing: "压缩中……",
    editableBrief: "可编辑交接包（Markdown）",
    approxTokens: "约 {n} tokens",
    equivCmd: "等效终端命令",
    copy: "复制",
    copied: "已复制",
    writeHandoffFile: "写入 .ctxbaton/handoff.md",
    copyBrief: "复制交接包",
    launchIn: "在 {target} 中拉起",
    launching: "拉起中……",
    savedTo: "已保存至 {path}",

    // Raw transfer
    rawIntroTitle: "原生 JSONL 会话直译（UCF → 目标 CLI）",
    rawIntroDesc:
      "直接将标准化后的对话写入目标 CLI 的本地会话目录，便于原样执行 claude --resume 或 codex resume。适合 3 万 tokens 以内的短中会话。",
    rawTokenWarning:
      "该会话估算约 {n} tokens（超过 3 万），更推荐使用 Smart Handoff；原生直译将自动保留最近 60 轮核心对话。",
    rawClaudeDesc: "写入 ~/.claude/projects/<cwd>/<uuid>.jsonl，支持 claude --resume",
    rawCodexDesc: "写入 ~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl，支持 codex resume",
    writeNativeOnly: "仅写入原生文件",
    writeAndResume: "写入并在 {target} 中恢复",
    translating: "直译中……",
    nativeExported: "已导出原生会话（{n} 轮对话）",
    nativeLaunched: "，并已在终端拉起！",
    resumeCmd: "恢复命令",

    // Config Hub (inline view)
    configHubTitle: "配置同步中心",
    configHubSubtitle: "统一维护项目 AGENTS.md / CLAUDE.md 与跨 IDE MCP 服务，写入前自动备份。",
    workspaceLabel: "当前项目",
    rulesTab: "项目规则",
    mcpTab: "MCP 服务",
    inSync: "已同步",
    missing: "未创建",
    syncRules: "同步规则",
    discoveredMcp: "已发现的 MCP 服务（点击回填到下方表单）",
    noMcpFound: "暂未在项目或全局配置中发现 MCP 服务。",
    addOrSyncMcp: "新增或跨工具同步 MCP 服务",
    serverName: "服务名称",
    httpUrl: "HTTP 地址（stdio 模式留空）",
    stdioCmd: "启动命令（stdio）",
    stdioArgs: "启动参数（空格分隔）",
    syncTargets: "同步目标",
    syncMcpBtn: "同步 MCP",

    // Settings (inline view)
    settingsTitle: "偏好设置",
    settingsSubtitle: "所有配置仅保存在本机应用目录（0600 权限），绝不上传。",
    appearanceSection: "外观与语言",
    themeLabel: "外观主题",
    themeSystem: "跟随系统",
    themeLight: "浅色",
    themeDark: "深色",
    langLabel: "界面语言",
    autostartLabel: "登录时自动启动",
    autostartHint: "开机后静默常驻 macOS 菜单栏，随时按 ⌘⇧H 唤起",
    autostartHintWin: "开机后静默常驻系统托盘，随时按 Ctrl+Shift+H 唤起",
    llmSection: "Smart Handoff 语义压缩模型",
    providerLabel: "模型提供方",
    providerNone: "仅本地规则引擎（离线、免费）",
    providerOpenai: "OpenAI 及兼容接口（DeepSeek / OpenRouter 等）",
    providerAnthropic: "Anthropic Claude",
    providerGemini: "Google Gemini",
    providerOllama: "本地 Ollama（私密、免 Key）",
    modelLabel: "模型名称",
    baseUrlLabel: "接口地址",
    apiKeyLabel: "API Key",
    launcherSection: "一键拉起配置",
    terminalLabel: "macOS 终端偏好（Claude Code / Codex CLI）",
    terminalAuto: "自动（优先 iTerm2，否则系统终端）",
    terminalIterm: "iTerm2",
    terminalApple: "macOS 终端",
    claudeModeLabel: "Claude 拉起方式",
    claudeModeAuto: "自动（优先 Claude 桌面端 App，否则走终端 CLI）",
    claudeModeDesktop: "Claude 桌面端 App（claude://code/new + 复制交接包）",
    claudeModeCli: "终端 Claude Code CLI（打开终端直接载入交接包）",
    codexModeLabel: "Codex 拉起方式",
    codexModeAuto: "自动（已装 Codex 桌面端则打开 App，否则走终端 CLI）",
    codexModeDesktop: "Codex 桌面端 App（打开项目 + 复制交接包）",
    codexModeCli: "终端 Codex CLI（自动优先使用内置完好二进制）",
    agyModeLabel: "Antigravity 拉起方式",
    agyModeDesktop: "Antigravity 桌面端 App（默认 · 直接唤起应用并复制交接包）",
    agyModeCli: "终端 agy CLI（在终端中启动交互会话）",
    agyLsAddr: "Antigravity 本地接口地址（可选）",
    agyCsrf: "Antigravity CSRF 令牌（可选）",
    updateSection: "软件更新（OTA）",
    currentVersionLabel: "当前版本",
    updateHint: "仅在你主动点击时检查 GitHub Releases 签名更新包",
    checkUpdatesBtn: "检查更新",
    checkingUpdates: "正在检查…",
    upToDate: "已是最新版本",
    updateAvailable: "发现新版本 v{version}",
    installUpdateBtn: "下载并重启更新",
    downloadingUpdate: "正在下载更新…",
    installingUpdate: "正在校验签名并安装…",
    restartingApp: "安装完成，正在重启…",
    saveSettings: "保存设置",
    saved: "已保存",
    back: "返回",
  },
  en: {
    appName: "CtxBaton",
    navRelay: "Handoff",
    navHistory: "History",
    navConfig: "Config Sync",
    step1Title: "1. Pick a Session",
    step2Title: "2. Review Context",
    step3Title: "3. Send To",
    step3Hint: "Click a target to export the handoff brief and launch it:",
    claudeLaunchDesc: "Open Claude Desktop (Code) with handoff brief",
    codexLaunchDesc: "Seed a new Codex thread with context & open it",
    agyLaunchDesc: "Open Antigravity Desktop with handoff brief",
    viewTranscriptLink: "View full transcript →",
    sendToRelay: "Handoff this session",
    advancedRawToggle: "Advanced: Native --resume Transfer",
    searchRelayPlaceholder: "Filter sessions or repos…",
    progressTitle: "Handing Off Context",
    progressDoneTitle: "Handoff Complete",
    progressErrorTitle: "Handoff Failed",
    progressStepPrepare: "Prepare handoff brief & workspace",
    progressStepSeed: "Inject context into target agent",
    progressStepOpen: "Focus & open target application",
    doneBtn: "Done",
    closeBtn: "Close",
    searchPlaceholder: "Search sessions, code snippets, or errors across IDEs…",
    allSources: "All",
    allWorkspaces: "All Workspaces",
    scratchpad: "Scratchpad",
    scratchpadTip: "Ephemeral sessions not tied to a repo (e.g. Documents/Codex, /tmp)",
    noWorkspace: "No Workspace",
    sessionsCount: "{n} sessions",
    liveStatus: "Live",
    indexing: "Indexing",
    syncNow: "Sync now",
    configHub: "Config Hub",
    settings: "Settings",
    languageToggle: "中文",
    emptySessions: "No matching sessions.",
    scanningSessions: "Scanning local IDE sessions…",
    selectSessionHint: "Use ↑ ↓ to browse sessions, press Enter to hand off.",
    loadingDetail: "Loading session…",

    // Intelligence card & preview
    briefTab: "Brief",
    transcriptTab: "Transcript",
    artifactsTab: "Artifacts",
    handoffTab: "Handoff",
    goalHeading: "Initial Goal",
    activityHeading: "Key Activity",
    recentHeading: "Latest Context",
    artifactsHeading: "Artifacts",
    noArtifacts: "No Markdown artifacts found for this session.",
    noEvents: "No conversation events available in this session.",
    editedFiles: "Files touched",
    commandsRun: "Commands run",
    errorsFound: "Errors",
    showToolOutputs: "Show raw tool outputs",
    toolsCollapsedSummary: "{n} tool actions",
    userRole: "You",
    assistantRole: "Assistant",
    archived: "Archived",
    justNow: "Just now",
    minutesAgo: "{n}m ago",
    hoursAgo: "{n}h ago",
    daysAgo: "{n}d ago",

    // Bottom command bar
    handoffTo: "Handoff to",
    openStudio: "Customize",
    launchSuccess: "Launched target IDE",
    shortcutNavigate: "Navigate",
    shortcutHandoff: "Customize",
    shortcutLaunch: "Launch",

    // Handoff Studio
    backToPreview: "Back",
    smartMode: "Smart Handoff",
    rawMode: "Raw Native --resume",
    targetIde: "Target",
    includeGit: "Live Git Snapshot",
    includeArtifacts: "Include Artifacts",
    nextStepPlaceholder: "Optional: override Section 5 next-step instructions…",
    ruleDraft: "Rule Draft",
    aiCompress: "AI Compress",
    compressing: "Compressing…",
    editableBrief: "Editable Handoff Brief (Markdown)",
    approxTokens: "~{n} tokens",
    equivCmd: "Equivalent CLI Command",
    copy: "Copy",
    copied: "Copied",
    writeHandoffFile: "Write .ctxbaton/handoff.md",
    copyBrief: "Copy Brief",
    launchIn: "Launch in {target}",
    launching: "Launching…",
    savedTo: "Saved to {path}",

    // Raw transfer
    rawIntroTitle: "Native JSONL Translation (UCF → Target CLI)",
    rawIntroDesc:
      "Writes a native session file directly into Claude Code or Codex storage so you can continue with claude --resume or codex resume. Best under 30k tokens.",
    rawTokenWarning:
      "Estimated {n} tokens (> 30k). Smart Handoff is usually cheaper; Raw Transfer keeps the latest 60 normalized turns.",
    rawClaudeDesc: "Writes ~/.claude/projects/<cwd>/<uuid>.jsonl for claude --resume",
    rawCodexDesc: "Writes ~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl for codex resume",
    writeNativeOnly: "Write Native File",
    writeAndResume: "Write & Resume in {target}",
    translating: "Translating…",
    nativeExported: "Exported native session ({n} turns)",
    nativeLaunched: " and launched in terminal.",
    resumeCmd: "Resume Command",

    // Config Hub
    configHubTitle: "Config Hub",
    configHubSubtitle: "Sync AGENTS.md / CLAUDE.md and MCP servers across IDEs with automatic backups.",
    workspaceLabel: "Workspace",
    rulesTab: "Project Rules",
    mcpTab: "MCP Servers",
    inSync: "In Sync",
    missing: "Missing",
    syncRules: "Sync Rules",
    discoveredMcp: "Discovered MCP Servers (click to populate form)",
    noMcpFound: "No MCP servers detected across project or global IDE configs.",
    addOrSyncMcp: "Add or Sync MCP Server",
    serverName: "Server Name",
    httpUrl: "HTTP URL (leave empty for stdio)",
    stdioCmd: "Stdio Command",
    stdioArgs: "Arguments (space-separated)",
    syncTargets: "Sync to",
    syncMcpBtn: "Sync MCP",

    // Settings
    settingsTitle: "Settings",
    settingsSubtitle: "Stored locally with 0600 permissions in Application Support. Never uploaded.",
    appearanceSection: "Appearance & Language",
    themeLabel: "Appearance",
    themeSystem: "System",
    themeLight: "Light",
    themeDark: "Dark",
    langLabel: "Language",
    autostartLabel: "Launch at Login",
    autostartHint: "Start silently in the macOS menu bar, ready for ⌘⇧H",
    autostartHintWin: "Start silently in the system tray, ready for Ctrl+Shift+H",
    llmSection: "Smart Handoff LLM Compression",
    providerLabel: "Provider",
    providerNone: "Local Rule Engine Only (Offline, Free)",
    providerOpenai: "OpenAI / Compatible API (DeepSeek, OpenRouter, etc.)",
    providerAnthropic: "Anthropic Claude",
    providerGemini: "Google Gemini",
    providerOllama: "Local Ollama (Private, No Key)",
    modelLabel: "Model",
    baseUrlLabel: "Base URL",
    apiKeyLabel: "API Key",
    launcherSection: "One-Click Launcher",
    terminalLabel: "macOS Terminal (Claude Code / Codex CLI)",
    terminalAuto: "Auto (iTerm2 if installed, else Terminal)",
    terminalIterm: "iTerm2",
    terminalApple: "Apple Terminal",
    claudeModeLabel: "Claude Launch Mode",
    claudeModeAuto: "Auto (Claude Desktop App if installed, else Terminal CLI)",
    claudeModeDesktop: "Claude Desktop App (claude://code/new + copy brief)",
    claudeModeCli: "Terminal Claude Code CLI (open terminal & load brief)",
    codexModeLabel: "Codex Launch Mode",
    codexModeAuto: "Auto (Desktop App if installed, else Terminal CLI)",
    codexModeDesktop: "Codex Desktop App (open workspace + copy brief)",
    codexModeCli: "Terminal Codex CLI (auto-uses bundled binary)",
    agyModeLabel: "Antigravity Launch Mode",
    agyModeDesktop: "Antigravity Desktop App (Default · focus app + copy brief)",
    agyModeCli: "Terminal agy CLI (interactive terminal session)",
    agyLsAddr: "Antigravity LS Address (Optional)",
    agyCsrf: "Antigravity CSRF Token (Optional)",
    updateSection: "Software Update (OTA)",
    currentVersionLabel: "Current Version",
    updateHint: "Checks signed GitHub Releases on demand only",
    checkUpdatesBtn: "Check for Updates",
    checkingUpdates: "Checking…",
    upToDate: "Up to date",
    updateAvailable: "Update v{version} available",
    installUpdateBtn: "Download & Restart",
    downloadingUpdate: "Downloading update…",
    installingUpdate: "Verifying signature & installing…",
    restartingApp: "Installed, restarting…",
    saveSettings: "Save Settings",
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

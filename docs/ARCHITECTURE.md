# 跨 AI IDE 上下文枢纽（Context Hub）— 产品与技术架构方案

> **核心定位**：不取代任何原生 AI IDE，而是做运行在 **Claude Code、OpenAI Codex、Google Antigravity** 之上的**本地优先（Local-First）上下文中枢**——统一监听与索引会话、提供语义保真的一键跨工具交接（Handoff）、以及项目级 Rules/MCP 同步。

---

## 1. 为什么做“上下文枢纽”而非“大而全工作台”？

| 维度 | 重型统一工作台（如 Paseo / cdesktop） | 上下文枢纽（本方案） |
|---|---|---|
| **与原生 IDE 关系** | 试图替代官方客户端 | **拥抱原生 IDE**，保留各家独家能力（如 Antigravity 的浏览器/Artifact、CC 的原生 TUI） |
| **GUI IDE 兼容性** | 几乎只能调度 CLI Agent | 同时覆盖 **CLI（CC/Codex）+ GUI（Antigravity/Cursor）** |
| **核心护城河** | 拼编辑器/终端/Worktree 功能 | **统一会话资产库（UCF）+ 智能语义压缩交接 + 跨工具检索** |
| **采用门槛** | 极高（要求改变开发习惯） | **极低**（装好后后台静默索引，需要切工具或查记录时一键唤起） |

---

## 2. 系统总体架构（Tauri 2 + Rust + React）

```mermaid
flowchart TB
    subgraph NativeTools["本地 AI 编程工具（数据源 & 交付目标）"]
        CC["Claude Code\n(~/.claude/projects/*.jsonl)"]
        Codex["OpenAI Codex\n(~/.codex/sessions/*)"]
        AGY["Google Antigravity\n(~/.gemini/antigravity/brain/*)"]
    end

    subgraph Core["Rust 核心引擎 (Tauri Backend)"]
        Watcher["File Watcher (notify)\n实时监听增量变更"]
        Adapters["Adapter 插件层\n(Reader / Writer / Launcher)"]
        UCF["UCF 标准化层\nUniversal Context Format"]
        DB[("SQLite + FTS5\n会话索引 & 全文检索")]
        Handoff["双模式迁移引擎\n1. Raw Native 直译\n2. Smart Handoff 语义压缩"]
        ConfigSync["配置同步引擎\nAGENTS.md / CLAUDE.md / MCP"]
    end

    subgraph UI["桌面端前端 (React + TypeScript + Tailwind)"]
        Tray["菜单栏常驻 / 全局快捷键\n(一键 Handoff)"]
        Timeline["统一会话时间线 & 全文搜索"]
        Inspector["会话详情 / Diff / Artifact 预览"]
        SyncPanel["Rules & MCP 同步面板"]
    end

    NativeTools <--> Watcher
    Watcher --> Adapters
    Adapters <--> UCF
    UCF --> DB
    UCF <--> Handoff
    Handoff --> Adapters
    ConfigSync <--> NativeTools
    DB --> UI
    Handoff --> UI
    ConfigSync --> UI
```

---

## 3. 核心设计一：统一中间模型（UCF）

为避免陷入“N × N 两两转换”的维护地狱，所有工具的数据统一映射到 **UCF（Universal Context Format）**，复杂度降为 **2N**：

* **`Session`**：`id`、`source_tool`（`claude_code` / `codex` / `antigravity`）、`workspace_path`、`git_branch`、`title`、`updated_at`、`token_estimate`
* **`Turn` / `Event`**：
  * `UserMessage` / `AssistantMessage`
  * `ToolAction`（抽象为通用语义：`read_file`、`edit_file`、`run_command`、`search`、`browser`、`mcp_call`）
  * `ArtifactRef`（专门承载 Antigravity 的计划书、分析报告等 Markdown 资产，以及 CC/Codex 产出的设计文档）
* **`RepoSnapshot`**（迁移瞬间自动采集）：当前 `git status`、未提交的 `git diff --stat`、最近修改的核心文件列表

---

## 4. 核心设计二：三家 Adapter 读写策略

各家底层格式与开放程度不同，采用**务实分层**的适配策略：

| 工具 | 读取（Read / Watch） | 写入与唤起（Write / Launch） | 关键注意点 |
|---|---|---|---|
| **Claude Code** | 监听 `~/.claude/projects/<encoded-path>/*.jsonl`，解析 UUID 链式消息与 `tool_use` | **双路径**：① 原生写入 JSONL 并拉起 `claude --resume <id>`；② 通过新会话注入 Handoff 上下文 | JSONL 存在分支（fork/compact），需只取主干活跃路径 |
| **OpenAI Codex** | 监听 `~/.codex/sessions/` 下的 rollout JSONL 与本地会话索引 | **双路径**：① 原生写入 Codex session 并 `codex resume`；② 启动新会话注入 Handoff | 需处理 Codex 沙箱/审批元数据的默认值填充 |
| **Google Antigravity** | 监听 `~/.gemini/antigravity/brain/<conv-id>/` 下的 `transcript.jsonl` 与同目录 Markdown Artifacts | **官方接口优先**：通过本地对话接口 / CLI 创建新会话，注入 Handoff 并附带关键 Artifact，**不硬改私有二进制状态** | Artifact 往往比原始 chat log 更浓缩，读取时应优先提取 |

> [!TIP]
> **架构可扩展性**：把 Adapter 设计成清晰的 Rust Trait（`SessionAdapter`），未来接入 Cursor、Gemini CLI、OpenCode 时只需实现单个 Trait，无需改动核心引擎。

---

## 5. 核心设计三：双模式“无痛迁移”引擎（核心护城河）

直接把 A 模型的 10 万 Token 原始日志硬塞给 B 模型，往往既费钱又容易因为 Tool Schema 差异导致 B 模型“水土不服”。因此提供**双模式迁移**：

### 模式 A：Smart Handoff（语义压缩交接 — 默认推荐）
在迁移瞬间，结合 **UCF 历史 + 当前 Git Diff + 关键 Artifact**，调用轻量模型（支持用户自带 API Key 或本地 Ollama）生成一份高密度、结构化的交接包：
1. **核心目标与边界约束**
2. **已完成的工作**（精确到修改的文件与关键符号）
3. **已否决的方案与踩坑记录**（防止新模型重蹈覆辙，这是最有价值的上下文）
4. **当前卡点 / 最新报错栈**
5. **明确的下一步指令**

*优势*：省 80%+ Token、彻底跨模型兼容（Claude ↔ GPT ↔ Gemini）、天然兼容 GUI 和 CLI。

### 模式 B：Raw Native Transfer（原生格式直译）
适用于短会话（如 < 30k tokens）且在 CLI 之间（CC ↔ Codex）切换，直接做 Tool Call 映射并写入目标工具原生存储，实现真正的原样 `--resume`。

---

## 6. 核心界面与交互设计

桌面端保持极致克制，聚焦 **4 个高频场景**：

1. **全局菜单栏 / 快捷键（`Cmd+Shift+H`）**：正在某家 IDE 写代码突然限流或想换模型 → 呼出悬浮面板 → 自动识别当前活跃仓库的最新会话 → 一键选择目标 IDE + 迁移模式 → 直接拉起目标工具续写。
2. **统一会话中心（Timeline + Search）**：按项目（Workspace）聚合三家工具的所有历史会话，支持毫秒级 **SQLite FTS5 全文检索**（搜一个报错或函数名，立刻定位上次在哪个 IDE 里解决过）。
3. **交接预览与编辑（Handoff Studio）**：在发给目标 IDE 前，用户可直观预览/微调即将注入的上下文、勾选要附带的 Artifact 或 Diff 文件，做到“心里有底”。
4. **项目配置同步（Config Hub）**：在一个界面管理项目的全局指令与 MCP 配置，一键同步至 `CLAUDE.md`、`AGENTS.md` 及各家 MCP 配置文件。

---

## 7. 推荐工程结构与 MVP 路线图

```text
context-hub/
├── src-tauri/
│   ├── src/
│   │   ├── adapters/          # claude_code.rs / codex.rs / antigravity.rs
│   │   ├── ucf/               # Universal Context Format 定义
│   │   ├── watcher/           # notify 文件监听与防抖
│   │   ├── db/                # SQLite + FTS5 索引与查询
│   │   ├── handoff/           # Raw 转换器 + Smart 压缩引擎
│   │   ├── config_sync/       # CLAUDE.md / AGENTS.md / MCP 同步
│   │   └── commands/          # Tauri IPC Commands
├── src/                       # React + TypeScript + Tailwind + Zustand
│   ├── components/
│   ├── pages/                 # Sessions / Handoff / Search / Settings
│   └── stores/
└── docs/                      # UCF 规范文档（便于社区贡献新 Adapter）
```

### 分阶段落地计划
* **Phase 1（MVP — 2 周内可跑通）**：Tauri 2 骨架 + SQLite FTS5 + 三家只读 Adapter（自动扫描并展示本机 CC / Codex / Antigravity 所有会话）+ 全局搜索 + **Smart Handoff 导出（支持一键复制 / 写入 `.handoff.md` / CLI 拉起）**。
* **Phase 2（丝滑闭环）**：接入菜单栏悬浮快捷交接 + CC ↔ Codex 原生格式直译（`--resume`）+ Antigravity 本地接口一键建会话 + Git Diff 自动快照。
* **Phase 3（生态扩展）**：项目级 Rules / MCP 同步中心 + 开放 Adapter 规范吸引社区贡献 Cursor / Gemini CLI / OpenCode 插件。

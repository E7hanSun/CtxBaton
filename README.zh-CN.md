<div align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="88" height="88" alt="CtxBaton" />
  <h1>CtxBaton</h1>
  <p><strong>Pass your context baton across Claude Code, OpenAI Codex, and Google Antigravity.</strong></p>
  <p>开源、本地优先（Local-First）的跨 AI IDE 上下文枢纽 · 基于 Tauri 2 (Rust) + React 19</p>

  <p>
    <a href="./README.md">English</a> | <strong>简体中文</strong>
  </p>

  <p>
    <a href="https://github.com/E7hanSun/CtxBaton/actions/workflows/ci.yml"><img src="https://github.com/E7hanSun/CtxBaton/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="https://github.com/E7hanSun/CtxBaton/releases/latest"><img src="https://img.shields.io/github/v/release/E7hanSun/CtxBaton?label=Release" alt="Latest Release" /></a>
    <img src="https://img.shields.io/badge/Tauri-2.x-24C8DB?logo=tauri&logoColor=white" alt="Tauri 2" />
    <img src="https://img.shields.io/badge/Rust-Edition%202024-000000?logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/Platform-macOS%20%7C%20Windows-111111" alt="macOS & Windows" />
    <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-green" alt="MIT License" /></a>
  </p>
</div>

---

**CtxBaton** 不取代任何原生 AI IDE，而是运行在各家工具之上，帮你打破不同大模型与 IDE 之间的会话孤岛——把在一个工具里沉淀下来的上下文、代码改动与设计产物，像接力棒一样无缝交接给下一个 Agent 继续推进。

## 核心能力

### 1. 三步接力交接（Guided 1-2-3 Relay Pipeline）
- **① 选会话**：按时间、工具、项目快速定位会话，自动过滤子代理/内部噪声线程，按真实工作区与临时会话智能归类。
- **② 确认交接包**：实时预览与编辑高密度结构化交接包（核心目标、已完成变更、已否决方案、当前卡点、下一步指令），支持一键附带**实时 Git Diff 快照**与关联 Artifacts；提供**本地规则引擎（零延迟/零费用）**与**多厂商 LLM 深度压缩**（OpenAI-compatible / Anthropic / Gemini / Ollama）。会话里的 API Key、令牌、密码和私钥在生成交接包、发给 LLM 或原生直译之前会被替换为占位符。
- **③ 一键交给目标工具**（零粘贴自动唤起 + 实时进度弹窗）：
  - **→ OpenAI Codex**：自动探测本机 / 内置 `CodexCLI`，后台创建带完整上下文的持久化会话，直接通过 `codex://threads/<id>` 在 Codex Desktop 中打开（真实工作区原样保留，临时会话自动归位到 `~/Documents/Codex/YYYY-MM-DD/`）。
  - **→ Claude Code / Claude 桌面端**：默认优先走 Claude 桌面端。工作区已被 Claude Code 信任时，用一轮无界面的 `claude -p`（不加载 MCP，仅开放只读工具）在该工作区创建真实会话，再通过 `claude://resume` 在桌面端打开；其他目录或创建失败时，改为在该工作区打开预填好的草稿（`claude://code/new`），由你确认并发送。两种情况都会写入 `.ctxbaton/handoff.md` 并复制交接包。未安装桌面端或在设置中切换时走终端 `claude` CLI。
  - **→ Google Antigravity**：默认直接唤起 Antigravity 桌面端并写入 `.ctxbaton/handoff.md` + 复制交接包（配置本地 `ConversationService` 时自动直建带上下文会话；设置中也可切换为 `agy` 终端 CLI 模式）。
- **高级模式 · Raw Native `--resume` 直译**：把会话转写成 Claude Code 或 OpenAI Codex 的原生 JSONL 会话文件，可直接 `claude --resume` / `codex resume` 续接。保留最近 60 轮对话，工具调用压缩为摘要。

### 2. 毫秒级跨工具全文检索
- 基于 `notify` 后台实时监听 `~/.claude`、`~/.codex`、`~/.gemini/antigravity`，指纹比对增量更新。
- 流式 `.zst` 解压 + SQLite FTS5 全文索引，几百条超大会话可在百毫秒级完成检索与定位。

### 3. 项目配置同步中枢（Config Hub）
- 一眼查看项目下 `AGENTS.md` / `CLAUDE.md` 与三家工具的 MCP Server 配置状态。
- 支持一键跨工具同步，所有写入前自动生成时间戳备份。

---

## 架构概览

```mermaid
flowchart LR
  subgraph Sources["本地 AI 工具（只读监听）"]
    CC["Claude Code\n~/.claude"]
    CX["OpenAI Codex\n~/.codex"]
    AG["Google Antigravity\n~/.gemini/antigravity"]
  end

  subgraph Core["CtxBaton Rust Core (Tauri 2)"]
    ADP["SessionAdapter 层\n流式解析 / 增量指纹"]
    UCF["UCF 统一中间层\nSession · Event · Artifact"]
    DB["SQLite + FTS5\n毫秒级本地索引"]
    HO["Handoff 引擎\n规则 / LLM 压缩 / Git 快照 / Raw 直译"]
    CFG["Config Hub\nAGENTS.md & MCP 同步"]
  end

  subgraph Targets["零粘贴一键唤起"]
    TCC["Claude Code CLI"]
    TCX["Codex Desktop\ncodex://threads"]
    TAG["Antigravity\nAPI / agy CLI"]
  end

  CC & CX & AG --> ADP --> UCF --> DB
  UCF --> HO --> TCC & TCX & TAG
  CFG -.-> CC & CX & AG
```

---

## 快速开始

### 直接下载安装包

前往 [GitHub Releases](https://github.com/E7hanSun/CtxBaton/releases/latest) 下载正式版：

- **macOS（Apple Silicon / Intel）**：下载对应芯片的 `.dmg`，将 **CtxBaton.app** 拖入 `/Applications`。
  - 未公证版本首次打开若提示「已损坏」或受 Gatekeeper 隔离，执行一次解除隔离即可：`xattr -dr com.apple.quarantine /Applications/CtxBaton.app`
- **Windows（x64）**：下载并运行 `CtxBaton_*_x64-setup.exe`（或 `.msi`）。

### 环境要求

- **macOS**（Apple Silicon / Intel）或 **Windows 10/11**（x64）
- **Node.js** >= 20 & **pnpm** >= 9
- **Rust** >= 1.80（通过 `rustup` 安装）及对应平台构建工具（macOS Xcode CLT / Windows MSVC Build Tools）

### 本地开发

```bash
git clone https://github.com/E7hanSun/CtxBaton.git
cd CtxBaton
pnpm install
pnpm tauri dev
```

### 打包原生安装包

```bash
pnpm tauri build
```

构建产物位于：
- **macOS**：`src-tauri/target/release/bundle/macos/CtxBaton.app` 与 `src-tauri/target/release/bundle/dmg/CtxBaton_*.dmg`
- **Windows**：`src-tauri/target/release/bundle/nsis/CtxBaton_*_x64-setup.exe` 与 `src-tauri/target/release/bundle/msi/CtxBaton_*_x64_*.msi`

### 运行检查与测试

```bash
# 前端类型检查与构建
pnpm build

# Rust Clippy 静态检查与单元测试
cd src-tauri
cargo clippy --all-targets -- -D warnings
cargo test
```

---

## 隐私与安全边界

- **100% Local-First**：所有会话扫描、FTS5 索引与规则版交接包完全在本地完成，默认不发起任何外网请求。
- **可选 LLM 压缩**：CtxBaton 自身仅在你主动配置 API Key 并点击「AI 深度压缩」时，才会向你指定的模型端点（或本地 Ollama）发送当前待交接会话。密钥以 `0600` 权限仅保存在本地应用配置目录。
- **只读发现，写入只在你触发时发生**：扫描与索引对三家工具的会话库只读，任何情况下都不改动它们的私有数据库。会写入的只有这三类操作：
  - **交接**：通过官方 CLI / Deep Link 送达，并写入工作区的 `.ctxbaton/handoff.md`。在 Codex 或 Claude 中创建会话时，会用该工具自己的 CLI 以交接包为提示词跑一轮，因此点击后交接包会到达该工具的模型。
  - **Raw Native 直译**：在 `~/.claude/projects` 或 `~/.codex/sessions` 下新增一个会话文件（Codex 另在 `session_index.jsonl` 追加一行），不修改已有会话。
  - **配置同步**：改写你选中的规则文件与 MCP 配置，写入前先做带时间戳的备份。

---

## 文档

- 架构与 UCF 规范：[docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md)
- 三家工具真实存储 Schema 对照：[docs/SCHEMA_COMPARISON.md](./docs/SCHEMA_COMPARISON.md)
- 新 IDE 适配器开发指南：[docs/CONTRIBUTING_ADAPTER.md](./docs/CONTRIBUTING_ADAPTER.md)
- Agent 开发协作约定：[AGENTS.md](./AGENTS.md)

## 开源协议

[MIT](./LICENSE)

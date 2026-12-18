# CtxBaton

> **Pass your context baton across Claude Code, OpenAI Codex, and Google Antigravity.**

**CtxBaton** 是一款开源、本地优先（Local-First）的跨 AI IDE 上下文枢纽（Desktop Context Hub），基于 **Tauri 2 (Rust + React/TypeScript)** 构建。

它不取代任何原生 AI IDE，而是运行在各家工具之上，帮你打破不同大模型与 IDE 之间的会话孤岛：
- **统一监听与索引**：后台自动发现并索引本机 Claude Code、Codex、Antigravity 的历史会话，支持毫秒级全文检索（SQLite FTS5）。
- **双模式无痛交接（Handoff）**：
  - **Smart Handoff（推荐）**：结合会话历史、当前 `git diff` 与关键 Artifacts，智能提炼高密度结构化交接包（目标、已完成变更、已否决方案、当前卡点、下一步），省 80%+ Token 且避免跨模型“水土不服”。
  - **Raw Native Transfer**：支持 CLI 工具间的原生会话格式转换与 `--resume`。
- **项目配置中枢**：统一管理与同步 `AGENTS.md` / `CLAUDE.md` 与各家 MCP 配置。

## 技术栈

- **桌面端框架**：Tauri 2
- **后端核心**：Rust（`notify` 文件监听、`rusqlite` + FTS5、UCF 适配器引擎）
- **前端界面**：React + TypeScript + Tailwind CSS + Zustand

## 文档

- 产品与技术架构方案：[docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md)
- Agent 协作指南：[AGENTS.md](./AGENTS.md)

## 开发路线图

- [ ] **Phase 1 (MVP)**：Tauri 2 骨架 + SQLite FTS5 + 三家只读 Adapter（CC / Codex / Antigravity）+ 统一搜索 + Smart Handoff 导出
- [ ] **Phase 2**：菜单栏常驻与全局快捷键（`Cmd+Shift+H`）+ CC ↔ Codex 原生格式直译 + Antigravity 一键建会话 + Git Diff 快照
- [ ] **Phase 3**：Rules / MCP 同步中心 + 开放 Adapter 规范（支持 Cursor / Gemini CLI / OpenCode 等社区扩展）

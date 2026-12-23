# AGENTS.md — CtxBaton 开发指南

## 项目简介

**CtxBaton** 是一款基于 **Tauri 2 (Rust + React/TypeScript)** 的开源桌面端应用，定位为 **跨 AI IDE 上下文枢纽（Cross-IDE Context Hub）**。

当前打通三个工具：
1. **Claude Code (CC)**
2. **OpenAI Codex**
3. **Google Antigravity**

核心架构设计详见 `docs/ARCHITECTURE.md`。

## 设计原则

1. **Local-First & Privacy-First**：所有会话解析、索引和存储默认完全在用户本地完成，不上传未授权的聊天记录。
2. **不取代原生 IDE**：专注于上下文索引、检索、语义压缩交接（Smart Handoff）、原生转换（Raw Transfer）和配置同步。
3. **UCF 统一中间层**：所有工具适配器（Adapter）只负责与 UCF（Universal Context Format）双向映射，严禁编写 N×N 耦合转换逻辑。
4. **对 GUI IDE 保持安全边界**：读取可监听本地目录，但写入/唤起优先使用官方 CLI/API 或结构化 Handoff 注入，不破坏目标应用私有二进制数据库。

## 目录结构

```text
CtxBaton/
├── src-tauri/           # Rust 后端 (Tauri 2)
│   └── src/
│       ├── adapters/    # claude_code.rs / codex.rs / antigravity.rs
│       ├── ucf/         # Universal Context Format 核心数据结构
│       ├── watcher/     # notify 文件监听与防抖
│       ├── db/          # SQLite + FTS5 索引层
│       ├── handoff/     # Smart Handoff 压缩引擎 + Raw 转换器
│       ├── config_sync/ # CLAUDE.md / AGENTS.md / MCP 同步
│       └── commands/    # Tauri IPC Commands
├── src/                 # React + TypeScript + Tailwind 前端
└── docs/                # 架构与 UCF 规范文档
```

## 开发约定

- **分支与 PR 流程（GitHub Flow）**：日常开发从 `main` 切短分支（`feat/`、`fix/`、`chore/`、`docs/`），先在本地完成构建、测试与界面验证，再提 PR 并通过 Squash & Merge 合入 `main`（不强阻塞等待远程 CI check），避免直接向 `main` 推送。
- **界面文案克制**：不写冗余的副标题、防御性说明或下拉项括号注释，保持原生桌面应用的简洁感。
- 包管理器优先使用 `pnpm`（前端）与 `cargo`（Rust 后端）。
- 新增 IDE 支持时，需在 `src-tauri/src/adapters/` 下实现统一的 `SessionAdapter` Trait，并附带真实脱敏样例测试（fixture tests）。
- 变更代码后，保持 `cargo clippy --all-targets -- -D warnings`、`cargo test` 与 `pnpm build` 全部通过。

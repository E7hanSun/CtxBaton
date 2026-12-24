<div align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="88" height="88" alt="CtxBaton" />
  <h1>CtxBaton</h1>
  <p><strong>Pass your context baton across Claude Code, OpenAI Codex, and Google Antigravity.</strong></p>
  <p>An open-source, local-first cross-AI-IDE Context Hub built with Tauri 2 (Rust) + React 19.</p>

  <p>
    <strong>English</strong> | <a href="./README.zh-CN.md">简体中文</a>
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

**CtxBaton** does not replace your native AI IDEs. Instead, it sits quietly above them to break down session silos—letting you hand off accumulated context, live code changes, and design artifacts from one AI coding agent to another like a relay baton.

## Key Features

### 1. Guided 1-2-3 Relay Pipeline
- **① Pick a Session**: Quickly locate sessions by recency, tool, or workspace. Automatically filters subagent/internal noise threads and cleanly groups real project workspaces vs. ephemeral scratchpad chats.
- **② Review & Refine the Handoff Pack**: Preview and edit a high-density structured handoff package (Core Goal, Completed Changes, Rejected Approaches, Current Blockers, Next Steps) with optional **live Git diff snapshots** and linked artifacts. Supports both a **zero-latency local rule engine** and **multi-provider LLM semantic compression** (OpenAI-compatible / Anthropic / Gemini / Ollama). API keys, tokens, passwords and private keys found in the session are replaced with a placeholder before a brief is built, sent to an LLM, or transferred natively.
- **③ One-Click Zero-Paste Launch** (with live progress modal):
  - **→ OpenAI Codex**: Automatically resolves local or bundled `CodexCLI`, seeds a persisted Codex thread with your full handoff context in the background, and opens it directly in Codex Desktop via `codex://threads/<id>` (real project paths stay intact; ephemeral sessions route to `~/Documents/Codex/YYYY-MM-DD/`).
  - **→ Claude Code / Claude Desktop**: Defaults to launching the Claude Desktop App (`claude://code/new`) with `.ctxbaton/handoff.md` written and the brief copied to clipboard; automatically falls back to (or switches via Settings to) terminal `claude` CLI.
  - **→ Google Antigravity**: Directly focuses the Antigravity Desktop App with `.ctxbaton/handoff.md` and clipboard ready (or seeds a conversation automatically via `ConversationService` when configured; optional `agy` terminal CLI mode available in Settings).
- **Advanced · Raw Native `--resume` Transfer**: Rewrites a session as a native Claude Code or OpenAI Codex JSONL session file that you can resume directly with `claude --resume` or `codex resume`. It keeps the most recent 60 turns and condenses tool calls into summaries.

### 2. Millisecond Cross-IDE Full-Text Search
- Real-time background watching of `~/.claude`, `~/.codex`, and `~/.gemini/antigravity` via `notify` with fingerprint-based incremental indexing.
- Streaming `.zst` decompression + SQLite FTS5 indexing searches hundreds of large sessions in milliseconds.

### 3. Project Config Hub
- Inspect `AGENTS.md`, `CLAUDE.md`, and MCP server configurations across all three tools in one place.
- One-click cross-IDE synchronization with automatic timestamped backups before every write.

---

## Architecture Overview

```mermaid
flowchart LR
  subgraph Sources["Local AI Tools (Read-Only Watch)"]
    CC["Claude Code\n~/.claude"]
    CX["OpenAI Codex\n~/.codex"]
    AG["Google Antigravity\n~/.gemini/antigravity"]
  end

  subgraph Core["CtxBaton Rust Core (Tauri 2)"]
    ADP["SessionAdapter Layer\nStreaming Parse / Incremental FP"]
    UCF["UCF Intermediate Model\nSession · Event · Artifact"]
    DB["SQLite + FTS5\nLocal Full-Text Index"]
    HO["Handoff Engine\nRule / LLM / Git Diff / Raw Transfer"]
    CFG["Config Hub\nAGENTS.md & MCP Sync"]
  end

  subgraph Targets["Zero-Paste Launchers"]
    TCC["Claude Code CLI"]
    TCX["Codex Desktop\ncodex://threads"]
    TAG["Antigravity\nAPI / agy CLI"]
  end

  CC & CX & AG --> ADP --> UCF --> DB
  UCF --> HO --> TCC & TCX & TAG
  CFG -.-> CC & CX & AG
```

---

## Quick Start

### Download Prebuilt Installers

Download the latest release from [GitHub Releases](https://github.com/E7hanSun/CtxBaton/releases/latest):

- **macOS (Apple Silicon / Intel)**: Download the `.dmg` matching your chip and drag **CtxBaton.app** into `/Applications`.
  - If macOS quarantines the unsigned build, clear the flag once: `xattr -dr com.apple.quarantine /Applications/CtxBaton.app`
- **Windows (x64)**: Download and run `CtxBaton_*_x64-setup.exe` (or `.msi`).

### Prerequisites

- **macOS** (Apple Silicon / Intel) or **Windows 10/11** (x64, WebView2 runtime included on modern Windows)
- **Node.js** >= 20 & **pnpm** >= 9
- **Rust** >= 1.80 (via `rustup`) & Xcode Command Line Tools (macOS) / MSVC Build Tools (Windows)

### Development

```bash
git clone https://github.com/E7hanSun/CtxBaton.git
cd CtxBaton
pnpm install
pnpm tauri dev
```

### Build Native Installers

```bash
pnpm tauri build
```

Generated bundles:
- **macOS**: `src-tauri/target/release/bundle/macos/CtxBaton.app` & `src-tauri/target/release/bundle/dmg/CtxBaton_*.dmg`
- **Windows**: `src-tauri/target/release/bundle/nsis/CtxBaton_*_x64-setup.exe` & `src-tauri/target/release/bundle/msi/CtxBaton_*_x64_*.msi`

### Checks & Tests

```bash
# Frontend typecheck & production build
pnpm build

# Rust Clippy & unit tests
cd src-tauri
cargo clippy --all-targets -- -D warnings
cargo test
```

---

## Privacy & Safety Boundaries

- **100% Local-First**: All session scanning, FTS5 indexing, and rule-based handoff generation run entirely on your machine with zero outbound network calls by default.
- **Opt-In LLM Compression**: Context is only sent to an LLM endpoint (including local Ollama) when you explicitly configure a provider and click **AI Compress**. API keys are stored locally with `0600` file permissions.
- **Read-Only Discovery, Writes Only When You Ask**: Scanning and indexing open the three tools' session stores read-only, and their private databases are never modified. Only these actions write anything:
  - **Handoff**: delivered through official CLIs or deep links, plus `.ctxbaton/handoff.md` in the workspace.
  - **Raw Native Transfer**: adds one new session file under `~/.claude/projects` or `~/.codex/sessions` (for Codex, also one line appended to `session_index.jsonl`). Existing sessions are not touched.
  - **Config Sync**: rewrites the rule files and MCP configs you select, after taking a timestamped backup.

---

## Documentation

- Architecture & UCF Specification: [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md)
- Local Storage Schema Comparison: [docs/SCHEMA_COMPARISON.md](./docs/SCHEMA_COMPARISON.md)
- Contributing a New IDE Adapter: [docs/CONTRIBUTING_ADAPTER.md](./docs/CONTRIBUTING_ADAPTER.md)
- Agent Development Guide: [AGENTS.md](./AGENTS.md)

## License

[MIT](./LICENSE)

# Contributing to CtxBaton

Thanks for your interest in contributing to **CtxBaton**!

## Development Setup

### Prerequisites
- **macOS** (Apple Silicon / Intel) or **Windows 10/11** (x64)
- **Node.js** >= 20 and **pnpm** >= 9
- **Rust** >= 1.80 (`rustup`) with `clippy` and `rustfmt`

### Common Commands

```bash
pnpm install
pnpm tauri dev          # Run the desktop app locally with hot reload
pnpm build              # Frontend TypeScript check + Vite bundle
pnpm check:version      # Verify version sync across package.json, Cargo.toml, tauri.conf.json

cd src-tauri
cargo clippy --all-targets -- -D warnings
cargo test
```

## Pull Request Workflow (GitHub Flow)

1. Fork the repo and create a short-lived branch from `main` (`feat/...`, `fix/...`, `chore/...`, `docs/...`).
2. Keep each PR focused on a single concern.
3. Run all local checks (`pnpm check:version`, `pnpm build`, `cargo clippy --all-targets -- -D warnings`, `cargo test`).
4. Open a Pull Request against `main` and wait for all 3 CI checks (**Frontend**, **macOS**, **Windows**) to pass.

## Design & Code Principles

- **Local-First & Privacy-First**: Never send session contents or tokens over the network without explicit user action. Open third-party SQLite stores strictly read-only.
- **UCF Intermediate Layer**: Every IDE adapter in `src-tauri/src/adapters/` maps to UCF (`src-tauri/src/ucf/mod.rs`). Never introduce N x N tool-to-tool coupling.
- **Restrained UI Copy**: Keep labels short and native. Avoid redundant subtitles, defensive disclaimers, or long parenthetical explanations inside dropdown options.
- **Fixture Tests**: When adding or changing an IDE adapter, include desensitized unit tests (`#[cfg(test)]`) with zero personal paths or secrets.

Want to add support for a new AI IDE (e.g. Cursor, Gemini CLI, OpenCode)? Read [docs/CONTRIBUTING_ADAPTER.md](./docs/CONTRIBUTING_ADAPTER.md) for the step-by-step guide.

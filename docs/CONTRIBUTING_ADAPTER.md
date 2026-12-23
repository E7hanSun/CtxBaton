# 适配器开发指南（Contributing an Adapter）

CtxBaton 的核心设计原则之一是 **UCF（Universal Context Format）统一中间层**：每个 AI IDE / CLI 工具只需实现一个只读适配器，将本地会话映射为 UCF 结构，即可自动获得全局检索（SQLite FTS5）、三步接力交接（Smart Handoff）、Git 快照与工作区归类能力，**严禁编写 $N \times N$ 耦合转换逻辑**。

---

## 1. 安全与性能红线

在编写新适配器前，请务必遵循以下约定：

1. **只读边界（Read-Only Discovery）**：
   - 解析器永远以只读方式读取目标工具目录；打开第三方 SQLite 时必须使用 `OpenFlags::SQLITE_OPEN_READ_ONLY`。
   - 严禁修改目标 GUI 应用的私有二进制状态库。
2. **无锁增量扫描**：
   - `sync_all_adapters_lockfree()` 在不持有 SQLite 锁的情况下并行/顺序扫描磁盘，并通过 `(source_mtime_ms, source_size_bytes)` 指纹跳过未变更会话。
   - **扫描结果即事实**：`discover_sessions()` 每次都要返回该工具当前存在的全部会话，本次没返回的会话会从索引中移除。扫描失败（目录不可读、数据库打不开）时必须返回 `Err`，不要返回空列表，否则已索引的会话会被清空。
   - **全文提取有时间预算**：每轮同步只在预算内调用 `extract_fts_body()`（从最新的会话开始），其余会话先按标题和预览入库，由后台补完。因此 `discover_sessions()` 要保持轻量，重活放在 `extract_fts_body()` 里。
   - 若工具将多条会话记录在单一索引/大文件中，请重写 `discover_with_bodies()` 一次遍历产出 `inline_fts_body`，避免 $O(N^2)$ 重复扫盘。
3. **流式解析与内存上限**：
   - 使用 `adapters::open_maybe_zst()` 流式读取 `.jsonl` 或 `.zst` 压缩日志，避免一次性读入几百 MB 的文件。
   - 使用 `ucf::truncate_utf8()` 约束单条事件长度（`MAX_EVENT_CONTENT_BYTES`）与 FTS 摘要长度（`DEFAULT_FTS_BODY_BUDGET_BYTES`）。
   - 长会话保留首尾：`load_detail()` 用 `adapters::collect_windowed_events()`，`extract_fts_body()` 用 `collect_events_near_ends()` 加 `fts_body_from_events()`，不要读满上限就停在会话开头。
4. **噪声过滤**：
   - 过滤子代理内部派生线程、空会话，以及工具自动注入的系统/插件目录块，避免污染用户的会话列表与搜索结果。

---

## 2. UCF 核心接口

### `SessionAdapter` Trait

定义位于 `src-tauri/src/adapters/mod.rs`：

```rust
pub trait SessionAdapter: Send + Sync {
    fn tool(&self) -> SourceTool;

    /// 扫描本地目录，返回会话元信息列表（需填充稳定的 native_id、source_mtime_ms、source_size_bytes）
    fn discover_sessions(&self) -> Result<Vec<Session>, AdapterError>;

    /// 可选覆盖：扫描时顺带返回 FTS 索引文本，避免二次打开大文件
    fn discover_with_bodies(&self) -> Result<Vec<DiscoveredSession>, AdapterError> { ... }

    /// 加载单条会话的结构化事件时间线与 Artifacts（受 max_events 上限控制）
    fn load_detail(&self, session: &Session, max_events: usize) -> Result<SessionDetail, AdapterError>;

    /// 提取用于 SQLite FTS5 全文检索的纯文本（受 max_bytes 上限控制）
    fn extract_fts_body(&self, session: &Session, max_bytes: usize) -> Result<String, AdapterError>;
}
```

### UCF 数据模型

定义位于 `src-tauri/src/ucf/mod.rs`：

- `SourceTool`：工具枚举（`snake_case` 序列化）。
- `Session`：会话元数据，全局唯一主键通过 `Session::make_id(tool, native_id)` 生成（格式 `<tool>:<native_id>`）。
- `Event`：标准化消息/工具调用事件（`EventRole::{User, Assistant, Tool, System, Artifact}` 与 `ToolKind::classify()`）。
- `ArtifactRef`：关联的设计文档、计划、报告等本地产物引用。

---

## 3. 接入新工具的完整步骤（以 Cursor / OpenCode 为例）

### Step 1：扩展 `SourceTool` 枚举与前端展示

1. 在 `src-tauri/src/ucf/mod.rs` 的 `SourceTool` 中新增变体，并补齐 `as_str()`、`parse()`、`display_name()`。
2. 在 `src-tauri/src/db/mod.rs` 检查统计与筛选查询（如 `count_by_tool`）。
3. 在前端同步新增对应类型与视觉标识：
   - `src/types/ucf.ts`：`SourceTool` 联合类型与 `SyncSummary` 字段。
   - `src/components/BrandIcons.tsx`：添加品牌单色/官方 SVG 图标。
   - `src/i18n/index.ts`：补充中英文名称与启动描述。

### Step 2：实现 `src-tauri/src/adapters/<your_tool>.rs`

最小实现骨架：

```rust
use std::path::PathBuf;

use crate::adapters::{
    file_fingerprint, AdapterError, SessionAdapter, MAX_EVENT_CONTENT_BYTES,
};
use crate::ucf::{
    make_preview, truncate_utf8, Event, EventRole, Session, SessionDetail, SourceTool,
};

pub struct MyToolAdapter {
    root_dir: PathBuf,
}

impl Default for MyToolAdapter {
    fn default() -> Self {
        let root_dir = dirs::home_dir()
            .unwrap_or_default()
            .join(".mytool");
        Self { root_dir }
    }
}

impl MyToolAdapter {
    #[cfg(test)]
    pub fn with_root(root_dir: PathBuf) -> Self {
        Self { root_dir }
    }
}

impl SessionAdapter for MyToolAdapter {
    fn tool(&self) -> SourceTool {
        SourceTool::MyTool
    }

    fn discover_sessions(&self) -> Result<Vec<Session>, AdapterError> {
        if !self.root_dir.exists() {
            return Ok(Vec::new());
        }
        // 遍历本地会话文件，构造 Session 列表，填充 file_fingerprint(&path)
        Ok(Vec::new())
    }

    fn load_detail(
        &self,
        session: &Session,
        max_events: usize,
    ) -> Result<SessionDetail, AdapterError> {
        let events: Vec<Event> = Vec::new();
        // 解析为标准化 Event，超长文本用 truncate_utf8(&text, MAX_EVENT_CONTENT_BYTES)
        let _ = (max_events, EventRole::User, make_preview, truncate_utf8, MAX_EVENT_CONTENT_BYTES);
        Ok(SessionDetail {
            session: session.clone(),
            events,
            artifacts: Vec::new(),
        })
    }

    fn extract_fts_body(
        &self,
        session: &Session,
        max_bytes: usize,
    ) -> Result<String, AdapterError> {
        let detail = self.load_detail(session, 120)?;
        let mut buf = String::new();
        for ev in detail.events {
            if matches!(ev.role, EventRole::User | EventRole::Assistant) {
                if !buf.is_empty() {
                    buf.push('\n');
                }
                buf.push_str(&ev.content);
                if buf.len() >= max_bytes {
                    break;
                }
            }
        }
        Ok(truncate_utf8(&buf, max_bytes))
    }
}
```

### Step 3：注册适配器与实时监听目录

1. 在 `src-tauri/src/adapters/mod.rs` 导出新模块，并将其加入 `default_adapters()` 和 `adapter_for()`。
2. 在 `src-tauri/src/watcher/mod.rs` 中添加目标工具的本地会话监听路径，以便后台 `notify` 实时触发增量索引。

### Step 4（可选）：接入一键唤起与原生直译

- **一键唤起（`src-tauri/src/handoff/launcher.rs`）**：
  - macOS 打包后的 `.app` 不会继承 `~/.zshrc` 中的 `PATH`，务必像 `resolve_codex_binary()` / `resolve_claude_binary()` / `resolve_agy_binary()` 一样显式探测常见绝对路径（Homebrew、nvm、`.local/bin`、App Bundle 内置 CLI 等）。
  - 保留真实项目工作区路径；对于临时/无工作区会话，使用 `resolve_target_cwd()` 路由到目标工具的原生临时目录。
- **原生格式直译（`src-tauri/src/handoff/raw_transfer.rs`）**：
  - 仅在目标工具具备公开、文档化的纯文本/JSONL 会话文件格式与 `--resume` CLI 时实现。

### Step 5：编写脱敏 Fixture 测试并校验

在适配器文件底部添加 `#[cfg(test)]` 模块，使用临时目录 + **完全脱敏**的真实格式样例（不含个人路径、Token、API Key 或真实聊天隐私）覆盖：
- `discover_sessions`：元数据、时间戳、工作区与标题解析；
- `load_detail`：角色映射、`ToolKind` 分类、截断边界与异常行容错；
- `extract_fts_body`：字节预算截断与 UTF-8 字符边界安全。

提交 PR 前执行全量校验：

```bash
cd src-tauri
cargo clippy --all-targets -- -D warnings
cargo test
cd ..
pnpm build
```

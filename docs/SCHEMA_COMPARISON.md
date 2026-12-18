# 三家 AI IDE 本地会话存储格式对照表（Schema Calibration）

> 本文档基于本机真实环境只读探查（完全脱敏，仅分析目录结构、文件名模式与字段 Schema）整理，用于校准 **CtxBaton** 的 **UCF（Universal Context Format）** 模型与各家 `SessionAdapter` 实现。

---

## 1. 总览对照表

| 维度 | Claude Code (`~/.claude`) | OpenAI Codex (`~/.codex`) | Google Antigravity (`~/.gemini/antigravity`) |
|---|---|---|---|
| **核心目录** | `projects/<encoded-cwd>/`<br>`history.jsonl`、`sessions/` | `sessions/YYYY/MM/DD/`<br>`archived_sessions/`<br>`session_index.jsonl` | `brain/<conv-id>/`<br>`conversation_summaries.db` |
| **主会话文件** | `projects/<encoded-cwd>/<uuid>.jsonl`<br>（子代理在 `<uuid>/subagents/*.jsonl`） | `rollout-<iso-ts>-<uuid>.jsonl`<br>⚠️ **历史会话多为 `.zst`（zstd 压缩）** | `brain/<conv-id>/.system_generated/logs/transcript.jsonl`（紧凑版）<br>`transcript_full.jsonl`（完整版） |
| **元数据索引** | `history.jsonl`（按提示词记录：`sessionId`, `project`, `display`, `timestamp`, `pastedContents`） | `state_5.sqlite`（`threads` 表）<br>`session_index.jsonl`（`id`, `thread_name`, `updated_at`）<br>`thread_history_1.sqlite` | `conversation_summaries.db`（`conversation_summaries` 表 + `conversations_fts` FTS5 表 + `conversation_parents` 表） |
| **项目/工作区字段** | 编码目录名（`-Users-...`）+ JSONL 内 `cwd`、`gitBranch` | `threads.cwd` / `git_branch` / `git_sha` / `git_origin_url`<br>JSONL `session_meta.payload.cwd` / `turn_context.payload.workspace_roots` | `conversation_summaries.workspace_uris`、`project_id` |
| **会话标题** | 首条 `user` 消息摘要 / `summary` 记录 | `threads.title` / `threads.name` / `session_index.jsonl` `thread_name` | `conversation_summaries.title`、`preview` |
| **时间与排序** | ISO-8601 `timestamp` | `threads.created_at(_ms)` / `updated_at(_ms)` / `recency_at(_ms)`<br>JSONL `timestamp` + `ordinal` | `conversation_summaries.last_modified_time` / `last_user_input_time`<br>JSONL `created_at` + `step_index` |
| **Token 统计** | `message.usage`（input/output/cache） | `threads.tokens_used`<br>JSONL `event_msg:token_count` / `token_usage_record` | `PLANNER_RESPONSE` 内的 `input_tokens`, `output_tokens`, `cache_read_tokens`, `model` |
| **压缩/分叉机制** | `uuid` + `parentUuid` 链表，`isSidechain`，`compact_boundary` | `compacted` 事件（含 `replacement_history`, `window_id`） | `parent_conversation_id`、`nesting_depth`（子代理嵌套） |
| **Artifact / 记忆资产** | `projects/<encoded-cwd>/memory/*.md` | `plans/`、`memories/`、`attachments/` | `brain/<conv-id>/*.md` + 配套 `*.metadata.json`（`summary`, `userFacing`, `updatedAt`, `requestFeedback`） |
| **本机实测状态** | `projects/` 下有 2 个目录与 13 个 `.md`，当前无活跃 `.jsonl`（已被清理），`history.jsonl` 存在（2.2 MB） | `sessions/` 共 282 个文件（**279 个 `.zst` + 3 个 `.jsonl`**），`archived_sessions/` 5 个 `.zst`，SQLite 索引完整 | `brain/` 共 17 个会话目录，16 个含 `transcript.jsonl` + `transcript_full.jsonl`，`conversation_summaries.db` 完整 |

---

## 2. 各家详细 Schema 解析

### 2.1 OpenAI Codex (`~/.codex`)

1. **轻量元数据（只读 SQLite 优先）**：`state_5.sqlite` → `threads` 表
   - 关键列：`id`, `rollout_path`, `created_at_ms`, `updated_at_ms`, `cwd`, `title`, `name`, `preview`, `first_user_message`, `tokens_used`, `archived`, `git_sha`, `git_branch`, `git_origin_url`, `model`, `model_provider`, `reasoning_effort`, `source`, `originator`, `attached_thread_parent_id`。
   - 优势：无需解压 279 个 `.zst` 文件即可秒级列出全部会话列表、工作区、Git 分支与 Token 消耗；仅在需要全文索引或查看详情/生成 Handoff 时按需流式读取 `.jsonl` 或解压 `.zst`。
2. **Rollout JSONL 事件类型**（顶层通用字段：`ordinal`, `timestamp`, `type`, `payload`）：
   - `session_meta`：`id`, `session_id`, `cwd`, `cli_version`, `model_provider`, `context_window`, `history_mode`, `source`, `thread_source`
   - `turn_context`：`turn_id`, `cwd`, `workspace_roots`, `model`, `effort`, `approval_policy`, `sandbox_policy`, `summary`
   - `response_item`（按 `payload.type` 区分）：
     - `message`：`role`（`developer` / `user` / `assistant`），`content[]`（`type`: `input_text` / `output_text` / `input_image`）
     - `reasoning`：`summary`, `content`, `encrypted_content`
     - `custom_tool_call` / `custom_tool_call_output`：`call_id`, `name`（如 `exec`）, `input` / `output`, `status`
     - `function_call` / `function_call_output`：`call_id`, `name`（如 `wait`, `js`）, `arguments` / `output`
   - `event_msg`：`task_started`, `item_completed`, `token_count`, `task_complete`, `thread_settings_applied`
   - `compacted`：上下文压缩事件（含 `window_id`, `message`, `replacement_history`）
   - `world_state`：环境状态快照

---

### 2.2 Google Antigravity (`~/.gemini/antigravity`)

1. **轻量元数据（只读 SQLite 优先）**：`conversation_summaries.db` → `conversation_summaries` 表
   - 关键列：`conversation_id`, `title`, `preview`, `step_count`, `last_modified_time`, `last_user_input_time`, `workspace_uris`, `status`, `source`, `project_id`, `agent_name`, `parent_conversation_id`, `nesting_depth`, `killed`。
   - 注意：只读连接（`SQLITE_OPEN_READ_ONLY`），不碰 `conversations/*.db` 私有状态库。
2. **会话日志**：`brain/<conv-id>/.system_generated/logs/transcript.jsonl`（紧凑版，适合默认读取；如遇 `truncated_fields` 再按行号回查 `transcript_full.jsonl`）
   - 顶层通用字段：`step_index`, `type`, `source`, `status`, `created_at`
   - `type` 枚举：
     - `USER_INPUT`（`source: USER_EXPLICIT`）：`content`, 可选 `media`
     - `PLANNER_RESPONSE`（`source: MODEL`）：`content`, `thinking`, `tool_calls[]`（`{name, args}`）, `model`, `input_tokens`, `output_tokens`, `cache_read_tokens`, `truncated_fields`
     - `GENERIC`（`source: MODEL`）：工具执行结果，含 `content`, 可选 `exit_code`, `error`, `truncated_fields`
     - `SYSTEM_MESSAGE` / `ERROR_MESSAGE`（`source: SYSTEM`）：`content`
   - 常见工具名：`run_command`, `read_file`, `write_file`, `edit_file`, `search_web`, `call_mcp_tool`, `webview_browser`, `invoke_subagent`, `update_steps`, `update_focus`
3. **Artifact 资产**：`brain/<conv-id>/*.md` + 配套 `*.metadata.json`（`summary`, `userFacing`, `updatedAt`, `requestFeedback`）。

---

### 2.3 Claude Code (`~/.claude`)

1. **目录与文件规范**：
   - 会话主文件：`~/.claude/projects/<encoded-cwd>/<session-uuid>.jsonl`（其中 `<encoded-cwd>` 将 `/` 替换为 `-`）
   - 全局输入历史：`~/.claude/history.jsonl`（字段：`sessionId`, `project`, `display`, `timestamp`, `pastedContents`）
   - 项目记忆/文档：`~/.claude/projects/<encoded-cwd>/memory/*.md`
2. **标准 JSONL Schema**（本机当前无留存活跃 `.jsonl`，将按官方结构实现并提供脱敏 Fixture 测试，同时在无 `.jsonl` 时优雅降级展示 `history.jsonl` 索引摘要）：
   - 顶层字段：`type`（`user` / `assistant` / `system` / `summary` / `progress`）, `uuid`, `parentUuid`, `sessionId`, `timestamp`, `cwd`, `gitBranch`, `isSidechain`, `message`
   - `message.content[]` 块类型：`text`, `thinking`, `tool_use`（`id`, `name`, `input`）, `tool_result`（`tool_use_id`, `content`, `is_error`）
   - 常见工具名：`Read`, `Edit`, `Write`, `Bash`, `Grep`, `Glob`, `WebFetch`, `Agent`

---

## 3. 对 UCF 模型与 Adapter 设计的 5 项关键校准建议

基于实测结果，建议在原 `docs/ARCHITECTURE.md` 基础上做以下校准：

1. **Codex 必须支持 `.zst` 流式解压**：Rust 后端引入 `zstd` crate，透明读取 `.jsonl` 与 `.jsonl.zst`，否则会漏掉约 98% 的历史 Codex 会话。
2. **分层加载（Metadata First, Content Lazy/Indexed）**：
   - Codex 直接只读查询 `state_5.sqlite` 的 `threads` 表，Antigravity 直接只读查询 `conversation_summaries.db` 的 `conversation_summaries` 表，快速建立会话列表；
   - 再由后台异步索引器读取 JSONL / `.zst` 写入 CtxBaton 自己的 SQLite FTS5 数据库（带文件 `mtime` + `size` 增量指纹，避免重复解析 360MB 级超大 Codex rollout 文件）。
3. **UCF `Session` 增加父子会话与归档字段**：
   - 增加 `parent_session_id: Option<String>`（对应 Antigravity `parent_conversation_id`、Codex `attached_thread_parent_id`、CC `subagents`），便于在 UI 中折叠子代理会话。
   - 增加 `is_archived: bool`、`model: Option<String>`、`git_branch: Option<String>`、`source_path: PathBuf`。
4. **UCF `ToolAction` 统一语义映射表**：
   - `ReadFile` ← CC `Read` / AGY `read_file`
   - `EditFile` ← CC `Edit`, `Write` / AGY `edit_file`, `write_file`
   - `RunCommand` ← CC `Bash` / Codex `exec` / AGY `run_command`
   - `Search` ← CC `Grep`, `Glob` / AGY `search_web`
   - `Browser` ← AGY `webview_browser`
   - `McpCall` ← AGY `call_mcp_tool` / CC `mcp__*`
   - `Other(String)` ← 兜底保留原工具名
5. **超大文件保护机制**：
   - 探查发现单个 Codex 会话 JSONL 可达 **360 MB**。解析器必须采用流式逐行读取（`BufReader`），并在单条 `tool_output` / `content` 超过阈值（如 16 KB）时对 FTS 索引正文做智能截断，防止内存暴涨和索引库膨胀。

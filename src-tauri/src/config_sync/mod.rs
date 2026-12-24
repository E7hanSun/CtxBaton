//! Project-level Rules (`AGENTS.md` / `CLAUDE.md`) and MCP configuration sync engine.
//! Every overwrite takes a timestamped backup first and aborts if the backup fails;
//! files that cannot be parsed are never rewritten.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use toml_edit::{Array, DocumentMut, Item, Table};

/// Timestamped backups kept per config file; older ones are pruned.
const MAX_BACKUPS_PER_FILE: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleFileState {
    pub name: String,
    pub path: String,
    pub exists: bool,
    pub size_bytes: u64,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerEntry {
    pub name: String,
    pub transport: String, // "stdio" | "http"
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub env_keys: Vec<String>,
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigHubSnapshot {
    pub workspace_path: String,
    pub rules: Vec<RuleFileState>,
    pub rules_in_sync: bool,
    pub mcp_servers: Vec<McpServerEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncRulesRequest {
    pub workspace_path: String,
    pub content: String,
    pub targets: Vec<String>, // e.g. ["AGENTS.md", "CLAUDE.md"]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncMcpRequest {
    pub workspace_path: String,
    pub name: String,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub targets: Vec<String>, // "project_mcp" | "claude_code" | "claude_desktop" | "codex" | "antigravity"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigSyncResult {
    pub written_paths: Vec<String>,
    pub backups: Vec<String>,
    pub message: String,
}

pub fn inspect_workspace_config(workspace_path: &str) -> Result<ConfigHubSnapshot, String> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    inspect_workspace_config_with_home(Path::new(workspace_path), &home)
}

pub fn inspect_workspace_config_with_home(
    workspace: &Path,
    home: &Path,
) -> Result<ConfigHubSnapshot, String> {
    let rule_names = ["AGENTS.md", "CLAUDE.md"];
    let mut rules = Vec::new();
    for name in rule_names {
        let p = workspace.join(name);
        let (exists, size_bytes, content) = if p.is_file() {
            let text = fs::read_to_string(&p).unwrap_or_default();
            let sz = text.len() as u64;
            (true, sz, text)
        } else {
            (false, 0, String::new())
        };
        rules.push(RuleFileState {
            name: name.to_string(),
            path: p.to_string_lossy().to_string(),
            exists,
            size_bytes,
            content,
        });
    }

    let rules_in_sync = rules.len() >= 2
        && rules[0].exists
        && rules[1].exists
        && rules[0].content.trim() == rules[1].content.trim();

    let mcp_servers = discover_all_mcp_servers(workspace, home);

    Ok(ConfigHubSnapshot {
        workspace_path: workspace.to_string_lossy().to_string(),
        rules,
        rules_in_sync,
        mcp_servers,
    })
}

pub fn sync_project_rules(req: &SyncRulesRequest) -> Result<ConfigSyncResult, String> {
    let ws = Path::new(&req.workspace_path);
    if !ws.is_dir() {
        return Err(format!("Workspace directory does not exist: {}", req.workspace_path));
    }

    let mut written_paths = Vec::new();
    let mut backups = Vec::new();
    let backup_dir = ws.join(".ctxbaton").join("backups");

    for target in &req.targets {
        if target != "AGENTS.md" && target != "CLAUDE.md" {
            return Err(format!("Unsupported rule target: {target}"));
        }
        let dest = ws.join(target);
        if dest.is_file() {
            crate::handoff::ensure_ctxbaton_dir(ws)
                .map_err(|e| format!("create backup dir failed: {e}"))?;
            backups.push(backup_file(&dest, &backup_dir, target)?);
        }
        write_atomic(&dest, &req.content)?;
        written_paths.push(dest.to_string_lossy().to_string());
    }

    Ok(ConfigSyncResult {
        message: format!("Synced rules to {} file(s).", written_paths.len()),
        written_paths,
        backups,
    })
}

pub fn sync_mcp_server(req: &SyncMcpRequest) -> Result<ConfigSyncResult, String> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    sync_mcp_server_with_home(req, &home)
}

pub fn sync_mcp_server_with_home(
    req: &SyncMcpRequest,
    home: &Path,
) -> Result<ConfigSyncResult, String> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err("MCP server name cannot be empty.".to_string());
    }
    if req.command.as_deref().unwrap_or("").trim().is_empty()
        && req.url.as_deref().unwrap_or("").trim().is_empty()
    {
        return Err("Either `command` (stdio) or `url` (http) must be provided.".to_string());
    }

    let mut written_paths = Vec::new();
    let mut backups = Vec::new();

    for target in &req.targets {
        match target.as_str() {
            "project_mcp" => {
                let p = Path::new(&req.workspace_path).join(".mcp.json");
                if let Some(bak) = merge_json_mcp_file(&p, name, req)? {
                    backups.push(bak);
                }
                written_paths.push(p.to_string_lossy().to_string());
            }
            "claude_code" => {
                let p = home.join(".claude.json");
                if let Some(bak) = merge_json_mcp_file(&p, name, req)? {
                    backups.push(bak);
                }
                written_paths.push(p.to_string_lossy().to_string());
            }
            "claude_desktop" => {
                let p = claude_desktop_config_path(home);
                if let Some(bak) = merge_json_mcp_file(&p, name, req)? {
                    backups.push(bak);
                }
                written_paths.push(p.to_string_lossy().to_string());
            }
            "antigravity" => {
                let p = home.join(".gemini").join("antigravity").join("mcp_config.json");
                if let Some(bak) = merge_json_mcp_file(&p, name, req)? {
                    backups.push(bak);
                }
                written_paths.push(p.to_string_lossy().to_string());
            }
            "codex" => {
                let p = home.join(".codex").join("config.toml");
                if let Some(bak) = upsert_codex_toml_mcp(&p, name, req)? {
                    backups.push(bak);
                }
                written_paths.push(p.to_string_lossy().to_string());
            }
            other => return Err(format!("Unknown MCP sync target: {other}")),
        }
    }

    Ok(ConfigSyncResult {
        message: format!("Synced MCP `{name}` to {} target(s).", written_paths.len()),
        written_paths,
        backups,
    })
}

fn discover_all_mcp_servers(workspace: &Path, home: &Path) -> Vec<McpServerEntry> {
    let mut map: BTreeMap<String, McpServerEntry> = BTreeMap::new();

    // 1. Project `.mcp.json`
    read_json_mcp_servers(&workspace.join(".mcp.json"), "project_mcp", &mut map);
    // 2. Claude Code `~/.claude.json` & `~/.claude/settings.json`
    read_json_mcp_servers(&home.join(".claude.json"), "claude_code", &mut map);
    read_json_mcp_servers(
        &home.join(".claude").join("settings.json"),
        "claude_code",
        &mut map,
    );
    // 2b. Claude Desktop `~/Library/Application Support/Claude/claude_desktop_config.json`
    read_json_mcp_servers(
        &claude_desktop_config_path(home),
        "claude_desktop",
        &mut map,
    );
    // 3. Antigravity `~/.gemini/antigravity/mcp_config.json` & `~/.gemini/antigravity/mcp/`
    read_json_mcp_servers(
        &home.join(".gemini").join("antigravity").join("mcp_config.json"),
        "antigravity",
        &mut map,
    );
    let agy_mcp_dir = home.join(".gemini").join("antigravity").join("mcp");
    if let Ok(entries) = fs::read_dir(&agy_mcp_dir) {
        for e in entries.flatten() {
            if e.path().is_dir()
                && let Some(name) = e.file_name().to_str()
            {
                let entry = map.entry(name.to_string()).or_insert_with(|| McpServerEntry {
                    name: name.to_string(),
                    transport: "plugin".to_string(),
                    command: None,
                    args: Vec::new(),
                    url: None,
                    env_keys: Vec::new(),
                    sources: Vec::new(),
                });
                push_unique(&mut entry.sources, "antigravity");
            }
        }
    }
    // 4. OpenAI Codex `~/.codex/config.toml`
    read_codex_toml_mcp_servers(&home.join(".codex").join("config.toml"), &mut map);

    map.into_values().collect()
}

fn read_json_mcp_servers(
    path: &Path,
    source_tag: &str,
    map: &mut BTreeMap<String, McpServerEntry>,
) {
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    let Some(servers) = v.get("mcpServers").and_then(|m| m.as_object()) else {
        return;
    };

    for (name, cfg) in servers {
        let command = cfg
            .get("command")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string());
        let args = cfg
            .get("args")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let url = cfg
            .get("url")
            .or_else(|| cfg.get("serverUrl"))
            .and_then(|s| s.as_str())
            .map(|s| s.to_string());
        let env_keys = cfg
            .get("env")
            .and_then(|e| e.as_object())
            .map(|obj| obj.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let transport = if url.is_some() { "http" } else { "stdio" }.to_string();

        let entry = map.entry(name.clone()).or_insert_with(|| McpServerEntry {
            name: name.clone(),
            transport: transport.clone(),
            command: command.clone(),
            args: args.clone(),
            url: url.clone(),
            env_keys: env_keys.clone(),
            sources: Vec::new(),
        });
        if entry.command.is_none() {
            entry.command = command;
        }
        if entry.args.is_empty() && !args.is_empty() {
            entry.args = args;
        }
        if entry.url.is_none() {
            entry.url = url;
        }
        for k in env_keys {
            push_unique(&mut entry.env_keys, &k);
        }
        push_unique(&mut entry.sources, source_tag);
    }
}

#[derive(Default)]
struct ParsedTomlMcp {
    command: Option<String>,
    args: Vec<String>,
    url: Option<String>,
}

/// Lightweight parser for `[mcp_servers.<name>]` sections in `~/.codex/config.toml`.
fn read_codex_toml_mcp_servers(path: &Path, map: &mut BTreeMap<String, McpServerEntry>) {
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    let mut current: Option<String> = None;
    let mut parsed: HashMap<String, ParsedTomlMcp> = HashMap::new();

    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            let header = &t[1..t.len() - 1].trim();
            if let Some(rest) = header.strip_prefix("mcp_servers.") {
                // Skip nested tables like `mcp_servers.foo.env`
                let name = rest
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .trim_matches('"')
                    .trim_matches('\'');
                if !name.is_empty() && !rest.contains('.') {
                    current = Some(name.to_string());
                    parsed.entry(name.to_string()).or_default();
                } else {
                    current = None;
                }
            } else {
                current = None;
            }
            continue;
        }

        if let Some(ref srv) = current
            && let Some((k, v)) = t.split_once('=')
        {
            let key = k.trim();
            let val = v.trim();
            if let Some(slot) = parsed.get_mut(srv) {
                match key {
                    "command" => {
                        slot.command = Some(val.trim_matches('"').trim_matches('\'').to_string());
                    }
                    "url" => {
                        slot.url = Some(val.trim_matches('"').trim_matches('\'').to_string());
                    }
                    "args" => {
                        if let Ok(arr) = serde_json::from_str::<Vec<String>>(val) {
                            slot.args = arr;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    for (name, slot) in parsed {
        let transport = if slot.url.is_some() { "http" } else { "stdio" }.to_string();
        let entry = map.entry(name.clone()).or_insert_with(|| McpServerEntry {
            name: name.clone(),
            transport,
            command: slot.command.clone(),
            args: slot.args.clone(),
            url: slot.url.clone(),
            env_keys: Vec::new(),
            sources: Vec::new(),
        });
        if entry.command.is_none() {
            entry.command = slot.command;
        }
        if entry.args.is_empty() && !slot.args.is_empty() {
            entry.args = slot.args;
        }
        if entry.url.is_none() {
            entry.url = slot.url;
        }
        push_unique(&mut entry.sources, "codex");
    }
}

/// Copy `src` to `<backup_dir>/<base_name>.<timestamp>.bak` and prune old backups.
/// Fails (so the caller aborts before writing) when the copy cannot be made.
fn backup_file(src: &Path, backup_dir: &Path, base_name: &str) -> Result<String, String> {
    fs::create_dir_all(backup_dir).map_err(|e| format!("create backup dir failed: {e}"))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%3f").to_string();
    let mut bak = backup_dir.join(format!("{base_name}.{stamp}.bak"));
    let mut n = 1;
    while bak.exists() {
        bak = backup_dir.join(format!("{base_name}.{stamp}-{n}.bak"));
        n += 1;
    }
    fs::copy(src, &bak).map_err(|e| {
        format!(
            "backup of {} failed, nothing was written: {e}",
            src.display()
        )
    })?;
    prune_old_backups(backup_dir, base_name);
    Ok(bak.to_string_lossy().to_string())
}

fn backup_beside(path: &Path) -> Result<String, String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    backup_file(path, dir, &format!("{file_name}.ctxbaton"))
}

fn prune_old_backups(backup_dir: &Path, base_name: &str) {
    let prefix = format!("{base_name}.");
    let Ok(entries) = fs::read_dir(backup_dir) else {
        return;
    };
    let mut ours: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .and_then(|name| name.strip_prefix(&prefix))
                .and_then(|rest| rest.strip_suffix(".bak"))
                .is_some_and(|stamp| {
                    stamp.len() >= 18 && stamp.chars().all(|c| c.is_ascii_digit() || c == '-')
                })
        })
        .collect();
    ours.sort();
    let excess = ours.len().saturating_sub(MAX_BACKUPS_PER_FILE);
    for old in ours.into_iter().take(excess) {
        let _ = fs::remove_file(old);
    }
}

/// Write via a sibling temp file + rename so a crash never leaves a half-written config.
/// Follows symlinks and keeps the existing file's permissions.
fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    let dest = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = dest.parent().unwrap_or_else(|| Path::new("."));
    let file_name = dest
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{file_name}.ctxbaton-tmp-{}", std::process::id()));

    let result = (|| {
        fs::write(&tmp, contents)?;
        if let Ok(meta) = fs::metadata(&dest) {
            fs::set_permissions(&tmp, meta.permissions())?;
        }
        fs::rename(&tmp, &dest)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write {} failed: {e}", path.display()));
    }
    Ok(())
}

fn requested_url(req: &SyncMcpRequest) -> Option<&str> {
    req.url.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

fn requested_command(req: &SyncMcpRequest) -> Option<&str> {
    req.command
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Upsert one server into a JSON `mcpServers` file. Only the transport fields are touched,
/// so `env`, `headers` and any other keys on an existing entry survive.
fn merge_json_mcp_file(
    path: &Path,
    name: &str,
    req: &SyncMcpRequest,
) -> Result<Option<String>, String> {
    let exists = path.is_file();
    let raw = if exists {
        fs::read_to_string(path).map_err(|e| format!("read {} failed: {e}", path.display()))?
    } else {
        String::new()
    };

    let mut root: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(&raw).map_err(|e| {
            format!(
                "{} is not valid JSON, left untouched: {e}",
                path.display()
            )
        })?
    };
    let obj = root.as_object_mut().ok_or_else(|| {
        format!(
            "{} is not a JSON object, left untouched.",
            path.display()
        )
    })?;
    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| {
            format!(
                "`mcpServers` in {} is not an object, left untouched.",
                path.display()
            )
        })?;

    let mut cfg = match servers.get(name) {
        Some(Value::Object(existing)) => existing.clone(),
        _ => Map::new(),
    };
    if let Some(url) = requested_url(req) {
        // Antigravity names this field `serverUrl`; keep whichever key the entry already uses.
        let key = if cfg.contains_key("serverUrl") && !cfg.contains_key("url") {
            "serverUrl"
        } else {
            "url"
        };
        cfg.insert(key.to_string(), Value::String(url.to_string()));
        cfg.remove("command");
        cfg.remove("args");
    } else if let Some(cmd) = requested_command(req) {
        cfg.insert("command".to_string(), Value::String(cmd.to_string()));
        cfg.insert("args".to_string(), json!(req.args));
        cfg.remove("url");
        cfg.remove("serverUrl");
    }
    servers.insert(name.to_string(), Value::Object(cfg));

    let serialized = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    let backup = if exists {
        Some(backup_beside(path)?)
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
        }
        None
    };
    write_atomic(path, &format!("{serialized}\n"))?;
    Ok(backup)
}

/// Upsert `[mcp_servers.<name>]` in Codex's `config.toml`, editing in place so comments,
/// formatting and unrelated keys (including the entry's own `env`) are preserved.
fn upsert_codex_toml_mcp(
    path: &Path,
    name: &str,
    req: &SyncMcpRequest,
) -> Result<Option<String>, String> {
    let exists = path.is_file();
    let raw = if exists {
        fs::read_to_string(path).map_err(|e| format!("read {} failed: {e}", path.display()))?
    } else {
        String::new()
    };
    let mut doc: DocumentMut = raw.parse().map_err(|e| {
        format!(
            "{} is not valid TOML, left untouched: {e}",
            path.display()
        )
    })?;

    let bad_shape = || {
        format!(
            "`mcp_servers` in {} has an unexpected shape, left untouched.",
            path.display()
        )
    };
    let servers = doc
        .entry("mcp_servers")
        .or_insert_with(|| {
            let mut t = Table::new();
            t.set_implicit(true);
            Item::Table(t)
        })
        .as_table_like_mut()
        .ok_or_else(bad_shape)?;
    if servers.get(name).is_none() {
        servers.insert(name, Item::Table(Table::new()));
    }
    let entry = servers
        .get_mut(name)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(bad_shape)?;

    if let Some(url) = requested_url(req) {
        entry.insert("url", toml_edit::value(url));
        entry.remove("command");
        entry.remove("args");
    } else if let Some(cmd) = requested_command(req) {
        entry.insert("command", toml_edit::value(cmd));
        let mut args = Array::new();
        for arg in &req.args {
            args.push(arg.as_str());
        }
        entry.insert("args", toml_edit::value(args));
        entry.remove("url");
    }

    let backup = if exists {
        Some(backup_beside(path)?)
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
        }
        None
    };
    write_atomic(path, &doc.to_string())?;
    Ok(backup)
}

fn claude_desktop_config_path(home: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home.join("Library")
            .join("Application Support")
            .join("Claude")
            .join("claude_desktop_config.json")
    }
    #[cfg(target_os = "windows")]
    {
        home.join("AppData")
            .join("Roaming")
            .join("Claude")
            .join("claude_desktop_config.json")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        home.join(".config")
            .join("Claude")
            .join("claude_desktop_config.json")
    }
}

fn push_unique(vec: &mut Vec<String>, val: &str) {
    if !vec.iter().any(|x| x == val) {
        vec.push(val.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_rules_and_mcp_sync_roundtrip() {
        let ws_dir = tempdir().unwrap();
        let home_dir = tempdir().unwrap();

        fs::write(ws_dir.path().join("AGENTS.md"), "# Team Rules\nUse pnpm.").unwrap();

        // Sync rules to both AGENTS.md and CLAUDE.md
        let res = sync_project_rules(&SyncRulesRequest {
            workspace_path: ws_dir.path().to_string_lossy().to_string(),
            content: "# Unified Rules\nUse pnpm & cargo.".to_string(),
            targets: vec!["AGENTS.md".to_string(), "CLAUDE.md".to_string()],
        })
        .unwrap();
        assert_eq!(res.written_paths.len(), 2);
        assert_eq!(res.backups.len(), 1);

        // Sync an MCP server across project_mcp, claude_code, claude_desktop, codex, antigravity
        let mcp_res = sync_mcp_server_with_home(
            &SyncMcpRequest {
                workspace_path: ws_dir.path().to_string_lossy().to_string(),
                name: "context7".to_string(),
                command: Some("npx".to_string()),
                args: vec!["-y".to_string(), "@upstash/context7-mcp".to_string()],
                url: None,
                targets: vec![
                    "project_mcp".to_string(),
                    "claude_code".to_string(),
                    "claude_desktop".to_string(),
                    "codex".to_string(),
                    "antigravity".to_string(),
                ],
            },
            home_dir.path(),
        )
        .unwrap();
        assert_eq!(mcp_res.written_paths.len(), 5);

        // Inspect snapshot and verify full convergence
        let snap = inspect_workspace_config_with_home(ws_dir.path(), home_dir.path()).unwrap();
        assert!(snap.rules_in_sync);
        assert_eq!(snap.mcp_servers.len(), 1);
        assert_eq!(snap.mcp_servers[0].name, "context7");
        assert_eq!(snap.mcp_servers[0].sources.len(), 5);
        assert!(snap.mcp_servers[0]
            .sources
            .iter()
            .any(|s| s == "claude_desktop"));
    }

    fn mcp_req(ws: &Path, targets: &[&str]) -> SyncMcpRequest {
        SyncMcpRequest {
            workspace_path: ws.to_string_lossy().to_string(),
            name: "context7".to_string(),
            command: Some("npx".to_string()),
            args: vec!["-y".to_string(), "@upstash/context7-mcp".to_string()],
            url: None,
            targets: targets.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn backups_in(dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().ends_with(".bak"))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn test_unparseable_config_is_never_overwritten() {
        let ws = tempdir().unwrap();
        let home = tempdir().unwrap();
        let broken_json = "{ \"numStartups\": 42, \"mcpServers\": { // trailing\n";
        let claude = home.path().join(".claude.json");
        fs::write(&claude, broken_json).unwrap();
        let err = sync_mcp_server_with_home(&mcp_req(ws.path(), &["claude_code"]), home.path())
            .unwrap_err();
        assert!(err.contains("not valid JSON"), "{err}");
        assert_eq!(fs::read_to_string(&claude).unwrap(), broken_json);

        fs::write(&claude, "[1, 2, 3]\n").unwrap();
        assert!(
            sync_mcp_server_with_home(&mcp_req(ws.path(), &["claude_code"]), home.path()).is_err()
        );
        assert_eq!(fs::read_to_string(&claude).unwrap(), "[1, 2, 3]\n");

        let broken_toml = "model = \"gpt-5\"\n[mcp_servers.foo\ncommand = 1\n";
        let codex = home.path().join(".codex").join("config.toml");
        fs::create_dir_all(codex.parent().unwrap()).unwrap();
        fs::write(&codex, broken_toml).unwrap();
        let err =
            sync_mcp_server_with_home(&mcp_req(ws.path(), &["codex"]), home.path()).unwrap_err();
        assert!(err.contains("not valid TOML"), "{err}");
        assert_eq!(fs::read_to_string(&codex).unwrap(), broken_toml);
    }

    #[test]
    fn test_json_sync_preserves_other_fields_and_key_order() {
        let ws = tempdir().unwrap();
        let home = tempdir().unwrap();
        let claude = home.path().join(".claude.json");
        fs::write(
            &claude,
            r#"{
  "zeta": 1,
  "mcpServers": {
    "other": { "command": "uvx", "args": ["x"] },
    "context7": {
      "type": "stdio",
      "command": "old",
      "args": ["old"],
      "env": { "CONTEXT7_API_KEY": "secret" }
    }
  },
  "alpha": { "nested": true }
}
"#,
        )
        .unwrap();
        let agy = home.path().join(".gemini").join("antigravity").join("mcp_config.json");
        fs::create_dir_all(agy.parent().unwrap()).unwrap();
        fs::write(
            &agy,
            r#"{ "mcpServers": { "context7": { "serverUrl": "https://old", "headers": { "Authorization": "Bearer t" } } } }"#,
        )
        .unwrap();

        sync_mcp_server_with_home(&mcp_req(ws.path(), &["claude_code"]), home.path()).unwrap();
        let text = fs::read_to_string(&claude).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        let entry = &v["mcpServers"]["context7"];
        assert_eq!(entry["command"], "npx");
        assert_eq!(entry["args"], json!(["-y", "@upstash/context7-mcp"]));
        assert_eq!(entry["env"]["CONTEXT7_API_KEY"], "secret");
        assert_eq!(entry["type"], "stdio");
        assert_eq!(v["mcpServers"]["other"]["command"], "uvx");
        assert_eq!(v["alpha"]["nested"], true);
        // Top-level keys keep the user's order instead of being re-sorted.
        assert!(text.find("\"zeta\"").unwrap() < text.find("\"mcpServers\"").unwrap());
        assert!(text.find("\"mcpServers\"").unwrap() < text.find("\"alpha\"").unwrap());

        let mut url_req = mcp_req(ws.path(), &["antigravity"]);
        url_req.command = None;
        url_req.args = Vec::new();
        url_req.url = Some("https://mcp.context7.com/mcp".to_string());
        sync_mcp_server_with_home(&url_req, home.path()).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&agy).unwrap()).unwrap();
        let entry = &v["mcpServers"]["context7"];
        assert_eq!(entry["serverUrl"], "https://mcp.context7.com/mcp");
        assert!(entry.get("url").is_none());
        assert_eq!(entry["headers"]["Authorization"], "Bearer t");
    }

    #[test]
    fn test_codex_toml_updates_existing_entry_in_place() {
        let ws = tempdir().unwrap();
        let home = tempdir().unwrap();
        let codex = home.path().join(".codex").join("config.toml");
        fs::create_dir_all(codex.parent().unwrap()).unwrap();
        fs::write(
            &codex,
            r#"# my codex config
model = "gpt-5"   # keep me

[mcp_servers.context7]
command = "old"
args = ["old"]

[mcp_servers.context7.env]
CONTEXT7_API_KEY = "secret"

[projects."/Users/demo/app"]
trust_level = "trusted"
"#,
        )
        .unwrap();

        sync_mcp_server_with_home(&mcp_req(ws.path(), &["codex"]), home.path()).unwrap();
        let text = fs::read_to_string(&codex).unwrap();
        assert!(text.contains("# my codex config"));
        assert!(text.contains("model = \"gpt-5\"   # keep me"));
        assert!(text.contains("trust_level = \"trusted\""));
        assert_eq!(text.matches("[mcp_servers.context7]").count(), 1);
        let doc: DocumentMut = text.parse().unwrap();
        let entry = &doc["mcp_servers"]["context7"];
        assert_eq!(entry["command"].as_str(), Some("npx"));
        assert_eq!(entry["args"].as_array().unwrap().len(), 2);
        assert_eq!(entry["env"]["CONTEXT7_API_KEY"].as_str(), Some("secret"));

        // A brand-new server is appended without disturbing the rest.
        let mut other = mcp_req(ws.path(), &["codex"]);
        other.name = "my.server".to_string();
        sync_mcp_server_with_home(&other, home.path()).unwrap();
        let text = fs::read_to_string(&codex).unwrap();
        let doc: DocumentMut = text.parse().unwrap();
        assert_eq!(doc["mcp_servers"]["my.server"]["command"].as_str(), Some("npx"));
        assert_eq!(doc["mcp_servers"]["context7"]["command"].as_str(), Some("npx"));
        assert!(!text.contains("[mcp_servers]\n"));
    }

    #[test]
    fn test_backups_are_distinct_and_pruned() {
        let ws = tempdir().unwrap();
        let home = tempdir().unwrap();
        let claude = home.path().join(".claude.json");
        let original = "{\n  \"original\": true\n}\n";
        fs::write(&claude, original).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&claude, fs::Permissions::from_mode(0o600)).unwrap();
        }

        let req = mcp_req(ws.path(), &["claude_code"]);
        let first = sync_mcp_server_with_home(&req, home.path()).unwrap();
        sync_mcp_server_with_home(&req, home.path()).unwrap();
        let baks = backups_in(home.path());
        assert_eq!(baks.len(), 2);
        // The first backup still holds the pre-sync content after a second sync.
        assert_eq!(fs::read_to_string(&first.backups[0]).unwrap(), original);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&claude).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        for _ in 0..MAX_BACKUPS_PER_FILE + 2 {
            sync_mcp_server_with_home(&req, home.path()).unwrap();
        }
        assert_eq!(backups_in(home.path()).len(), MAX_BACKUPS_PER_FILE);
        // No temp files are left behind.
        assert!(fs::read_dir(home.path())
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().contains("ctxbaton-tmp")));
    }

    #[cfg(unix)]
    #[test]
    fn test_rules_sync_writes_through_symlink() {
        let ws = tempdir().unwrap();
        fs::write(ws.path().join("AGENTS.md"), "old").unwrap();
        std::os::unix::fs::symlink("AGENTS.md", ws.path().join("CLAUDE.md")).unwrap();
        sync_project_rules(&SyncRulesRequest {
            workspace_path: ws.path().to_string_lossy().to_string(),
            content: "new".to_string(),
            targets: vec!["CLAUDE.md".to_string()],
        })
        .unwrap();
        assert!(fs::symlink_metadata(ws.path().join("CLAUDE.md")).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(ws.path().join("AGENTS.md")).unwrap(), "new");
    }
}

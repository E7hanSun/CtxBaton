//! Project-level Rules (`AGENTS.md` / `CLAUDE.md`) and MCP configuration sync engine.
//! Every write creates a `.bak` backup first to prevent accidental data loss.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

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
            fs::create_dir_all(&backup_dir)
                .map_err(|e| format!("create backup dir failed: {e}"))?;
            let bak = backup_dir.join(format!("{target}.bak"));
            let _ = fs::copy(&dest, &bak);
            backups.push(bak.to_string_lossy().to_string());
        }
        fs::write(&dest, &req.content).map_err(|e| format!("write {target} failed: {e}"))?;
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

fn merge_json_mcp_file(
    path: &Path,
    name: &str,
    req: &SyncMcpRequest,
) -> Result<Option<String>, String> {
    let mut backup = None;
    let mut root: Value = if path.is_file() {
        let bak_path = PathBuf::from(format!("{}.ctxbaton.bak", path.to_string_lossy()));
        let _ = fs::copy(path, &bak_path);
        backup = Some(bak_path.to_string_lossy().to_string());

        let raw = fs::read_to_string(path).map_err(|e| format!("read {} failed: {e}", path.display()))?;
        serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
        }
        json!({})
    };

    if !root.is_object() {
        root = json!({});
    }
    let obj = root.as_object_mut().unwrap();
    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !servers.is_object() {
        *servers = Value::Object(Map::new());
    }

    let mut cfg = Map::new();
    if let Some(url) = req.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        cfg.insert("url".to_string(), Value::String(url.to_string()));
    } else if let Some(cmd) = req.command.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        cfg.insert("command".to_string(), Value::String(cmd.to_string()));
        cfg.insert("args".to_string(), json!(req.args));
    }

    servers
        .as_object_mut()
        .unwrap()
        .insert(name.to_string(), Value::Object(cfg));

    let serialized = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    fs::write(path, format!("{serialized}\n"))
        .map_err(|e| format!("write {} failed: {e}", path.display()))?;
    Ok(backup)
}

fn upsert_codex_toml_mcp(
    path: &Path,
    name: &str,
    req: &SyncMcpRequest,
) -> Result<Option<String>, String> {
    let mut backup = None;
    let existing = if path.is_file() {
        let bak_path = PathBuf::from(format!("{}.ctxbaton.bak", path.to_string_lossy()));
        let _ = fs::copy(path, &bak_path);
        backup = Some(bak_path.to_string_lossy().to_string());
        fs::read_to_string(path).unwrap_or_default()
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
        }
        String::new()
    };

    let section_header = format!("[mcp_servers.\"{name}\"]");
    let alt_header = format!("[mcp_servers.{name}]");
    if existing.contains(&section_header) || existing.contains(&alt_header) {
        return Ok(backup);
    }

    let mut block = format!("\n{section_header}\n");
    if let Some(url) = req.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        block.push_str(&format!("url = {}\n", serde_json::to_string(url).unwrap()));
    } else if let Some(cmd) = req.command.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        block.push_str(&format!(
            "command = {}\n",
            serde_json::to_string(cmd).unwrap()
        ));
        block.push_str(&format!(
            "args = {}\n",
            serde_json::to_string(&req.args).unwrap()
        ));
    }

    let mut next = existing;
    if !next.ends_with('\n') && !next.is_empty() {
        next.push('\n');
    }
    next.push_str(&block);

    fs::write(path, next).map_err(|e| format!("write {} failed: {e}", path.display()))?;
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
}

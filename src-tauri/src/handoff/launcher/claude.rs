//! Claude Desktop and Claude Code CLI handoff launcher.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::Value;
use tauri::AppHandle;

use crate::handoff::settings::{ClaudeLaunchMode, LauncherSettings};
use crate::handoff::HandoffTarget;

use super::detect::{has_claude_desktop_app, resolve_claude_binary};
use super::terminal::{
    copy_to_clipboard, hide_windows_console, open_deep_link, open_in_terminal, open_url_or_path,
    percent_encode, wait_with_timeout,
};
use super::{emit_progress, handoff_seed_prompt, paste_shortcut_hint, LaunchResult};

/// The prompt for a Claude session that starts without the brief in it.
const CLAUDE_READ_HANDOFF_PROMPT: &str =
    "请先阅读 .ctxbaton/handoff.md 中的交接上下文，简短确认你已接手并等待我的下一条指令（暂不要修改文件）。";

/// How long the headless turn that creates a Claude session may take.
const CLAUDE_SEED_TIMEOUT: Duration = Duration::from_secs(120);

/// The only built-in tools the turn that creates a Claude session gets. It just takes the
/// brief in, so nothing that runs commands, edits files or reaches the network, whatever
/// the brief says and whatever the user's permission settings allow.
const CLAUDE_SEED_TOOLS: &str = "Read,Glob,Grep";

/// Keeps the first reply from telling the user that tools are missing: the limit ends
/// with the headless turn.
const CLAUDE_SEED_TOOLS_NOTE: &str =
    "（仅本轮只开放只读工具，之后的对话会恢复完整工具，回复中无需提及工具限制。）";

pub(super) async fn launch_claude(
    app: Option<&AppHandle>,
    resolved_cwd: Option<String>,
    handoff_file: Option<String>,
    title: &str,
    markdown: &str,
    settings: &LauncherSettings,
) -> Result<LaunchResult, String> {
    let target = HandoffTarget::ClaudeCode;
    let _ = copy_to_clipboard(markdown);
    let use_desktop = match settings.claude_launch_mode {
        ClaudeLaunchMode::DesktopApp => true,
        ClaudeLaunchMode::TerminalCli => false,
        ClaudeLaunchMode::Auto => has_claude_desktop_app(),
    };

    let claude_bin = resolve_claude_binary();

    if use_desktop {
        // A session is created headlessly only where Claude already trusts the
        // folder: `claude -p` skips the trust prompt and runs the folder's hooks.
        let seedable = resolved_cwd
            .clone()
            .filter(|ws| claude_trusts_workspace(ws));
        let mut failure: Option<String> = None;
        if let Some(ws) = seedable {
            emit_progress(
                app,
                "seeding",
                target,
                "Injecting handoff context into Claude Code & creating session…",
            );
            let seed_prompt = format!(
                "{}\n\n{CLAUDE_SEED_TOOLS_NOTE}",
                handoff_seed_prompt(title, markdown)
            );
            let bin = claude_bin.clone();
            let seeded = tauri::async_runtime::spawn_blocking(move || {
                seed_claude_session(&bin, &ws, &seed_prompt, CLAUDE_SEED_TIMEOUT)
            })
            .await
            .unwrap_or_else(|e| Err(format!("claude seed task failed: {e}")));

            match seeded {
                Ok(session_id) => {
                    emit_progress(
                        app,
                        "opening",
                        target,
                        "Opening the session in Claude Desktop…",
                    );
                    let (method, msg) = if open_url_or_path(&claude_resume_link(&session_id))
                        .is_ok()
                    {
                        (
                            "claude_desktop_session",
                            format!("已在 Claude 创建会话并打开（{session_id}）。"),
                        )
                    } else {
                        // The session exists; with no app to take the link,
                        // continue it in a terminal.
                        open_in_terminal(
                            resolved_cwd.as_deref(),
                            &claude_bin,
                            &["--resume", &session_id],
                            settings.terminal,
                        )
                        .map_err(|e| format!("已创建会话（{session_id}），但未能打开：{e}"))?;
                        (
                            "claude_cli_session",
                            format!(
                                "已创建会话（{session_id}），未能在 Claude 桌面端打开，已在终端继续。"
                            ),
                        )
                    };
                    emit_progress(app, "done", target, msg.clone());
                    return Ok(LaunchResult {
                        launched: true,
                        method: method.to_string(),
                        message: msg,
                        handoff_file,
                        conversation_id: Some(session_id),
                    });
                }
                Err(e) => failure = Some(e),
            }
        }

        // No session: a draft in the workspace that asks Claude to read the brief
        // (Claude has the user confirm the folder), or failing that just the app.
        emit_progress(
            app,
            "opening",
            target,
            "Opening a Claude Desktop draft in the workspace…",
        );
        let draft_opened = resolved_cwd.as_deref().is_some_and(|ws| {
            open_deep_link(&claude_draft_link(ws, CLAUDE_READ_HANDOFF_PROMPT)).is_ok()
        });
        let method = match (&failure, draft_opened) {
            (Some(_), _) => "claude_desktop_fallback",
            (None, true) => "claude_desktop_draft",
            (None, false) => "claude_desktop",
        };
        let prefix = failure
            .map(|reason| format!("自动建会话失败（{reason}），"))
            .unwrap_or_default();
        let msg = if draft_opened {
            format!("{prefix}已在 Claude 打开该工作区的草稿，发送即可继续。")
        } else {
            open_claude_desktop_app()?;
            format!(
                "{prefix}已打开 Claude，交接包已复制（按 {} 粘贴即可继续）。",
                paste_shortcut_hint()
            )
        };
        emit_progress(app, "done", target, msg.clone());
        return Ok(LaunchResult {
            launched: true,
            method: method.to_string(),
            message: msg,
            handoff_file,
            conversation_id: None,
        });
    }

    emit_progress(app, "seeding", target, "Preparing Claude Code CLI session…");
    let prompt = if handoff_file.is_some() {
        CLAUDE_READ_HANDOFF_PROMPT
    } else {
        "请继续此交接任务（交接包已复制到剪贴板）。"
    };
    emit_progress(app, "opening", target, "Opening terminal for Claude Code…");
    open_in_terminal(
        resolved_cwd.as_deref(),
        &claude_bin,
        &[prompt],
        settings.terminal,
    )?;
    let msg = "已在终端启动 Claude Code。".to_string();
    emit_progress(app, "done", target, msg.clone());
    Ok(LaunchResult {
        launched: true,
        method: "terminal_cli".to_string(),
        message: msg,
        handoff_file,
        conversation_id: None,
    })
}

/// Whether Claude Code has the user's trust on record for `workspace` or a folder above
/// it, which is how the CLI itself decides. `claude -p` skips the trust prompt and runs
/// the folder's hooks and settings, so a headless turn is only started where the user
/// has already answered that prompt.
fn claude_trusts_workspace(workspace: &str) -> bool {
    let config_path = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join(".claude.json"),
        _ => match dirs::home_dir() {
            Some(home) => home.join(".claude.json"),
            None => return false,
        },
    };
    let Ok(text) = std::fs::read_to_string(config_path) else {
        return false;
    };
    let Ok(config) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    // Claude records the folder under its real path.
    let Ok(real) = Path::new(workspace).canonicalize() else {
        return false;
    };
    workspace_trusted_in(&config, &real)
}

/// The trust lookup in Claude's `~/.claude.json`: `projects[<folder>].hasTrustDialogAccepted`.
fn workspace_trusted_in(config: &Value, workspace: &Path) -> bool {
    let Some(projects) = config.get("projects").and_then(Value::as_object) else {
        return false;
    };
    let trusted: Vec<String> = projects
        .iter()
        .filter(|(_, project)| {
            project.get("hasTrustDialogAccepted").and_then(Value::as_bool) == Some(true)
        })
        .map(|(folder, _)| trust_key(folder))
        .collect();
    workspace
        .ancestors()
        .any(|dir| trusted.contains(&trust_key(&dir.to_string_lossy())))
}

/// A folder path in the form the trust records are compared in: forward slashes, no
/// trailing one, and on Windows no `\\?\` prefix and no case.
fn trust_key(path: &str) -> String {
    let key = path.replace('\\', "/");
    let key = key.strip_prefix("//?/").unwrap_or(&key);
    let key = match key.trim_end_matches('/') {
        "" => "/",
        trimmed => trimmed,
    };
    if cfg!(windows) {
        key.to_lowercase()
    } else {
        key.to_string()
    }
}

/// Run one headless `claude -p` turn in `workspace` under a session id chosen here, so
/// a real session exists for the desktop app to open. The prompt goes in through stdin:
/// a brief is too long, and too full of quotes, for a command line. The turn runs
/// without MCP servers and with read-only tools.
fn seed_claude_session(
    claude_bin: &str,
    workspace: &str,
    prompt: &str,
    timeout: Duration,
) -> Result<String, String> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let mut cmd = Command::new(claude_bin);
    cmd.args([
        "-p",
        "--session-id",
        &session_id,
        "--tools",
        CLAUDE_SEED_TOOLS,
        "--strict-mcp-config",
    ])
    .current_dir(workspace)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    hide_windows_console(&mut cmd);
    #[cfg(unix)]
    {
        // Its own process group, so a timeout can kill what it started too.
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("spawn `{claude_bin} -p` failed: {e}"))?;
    // Written from a thread so a child that never reads cannot block past the timeout.
    // A child that exits early breaks the pipe; its exit status and output say why.
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = prompt.to_owned();
        std::thread::spawn(move || {
            let _ = stdin.write_all(prompt.as_bytes());
        });
    }
    wait_with_timeout(child, timeout, "claude -p")?;
    Ok(session_id)
}

/// The link that makes the desktop app import a CLI session and show it. The CLI's own
/// `claude --desktop --resume <id>` does the same hand-over but refuses to run without a
/// terminal, which a GUI app does not have.
fn claude_resume_link(session_id: &str) -> String {
    format!("claude://resume?session={session_id}")
}

/// `claude://code/new` for a draft in `workspace` with `prompt` filled in. The app asks
/// the user to confirm the folder and never sends the prompt on its own.
fn claude_draft_link(workspace: &str, prompt: &str) -> String {
    format!(
        "claude://code/new?folder={}&q={}",
        percent_encode(workspace),
        percent_encode(prompt)
    )
}

pub(super) fn open_claude_desktop_app() -> Result<(), String> {
    if open_url_or_path("claude://code/new").is_ok() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-a", "Claude"])
            .status()
            .map_err(|e| format!("open Claude Desktop failed: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let root = PathBuf::from(local);
            for exe in [
                root.join("AnthropicClaude").join("Claude.exe"),
                root.join("Programs").join("Claude").join("Claude.exe"),
            ] {
                if exe.is_file() {
                    Command::new(&exe)
                        .spawn()
                        .map_err(|e| format!("spawn Claude.exe failed: {e}"))?;
                    return Ok(());
                }
            }
        }
        Err("Claude Desktop app not found.".to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("Claude Desktop app is not supported on this platform.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::time::Instant;

    #[test]
    fn test_claude_draft_link_encodes_folder_and_prompt() {
        let link = claude_draft_link("/Users/demo/my app/项目", "读 a&b=c\n?");
        assert_eq!(
            link,
            "claude://code/new?folder=%2FUsers%2Fdemo%2Fmy%20app%2F%E9%A1%B9%E7%9B%AE\
             &q=%E8%AF%BB%20a%26b%3Dc%0A%3F"
        );
        assert_eq!(percent_encode("aZ09-._~"), "aZ09-._~");
        assert_eq!(
            claude_resume_link("8725b0e4-a52d-4875-82dd-360eb891ce6a"),
            "claude://resume?session=8725b0e4-a52d-4875-82dd-360eb891ce6a"
        );
    }

    /// A stand-in for the `claude` binary: records its arguments, working directory and
    /// stdin next to itself, then runs `tail`.
    #[cfg(unix)]
    fn fake_claude(dir: &Path, tail: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join("claude");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\npwd -P > \"$0.cwd\"\n\
                 cat > \"$0.stdin\"\n{tail}\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin.to_string_lossy().to_string()
    }

    #[cfg(unix)]
    #[test]
    fn test_seed_claude_session_runs_cli_in_workspace_with_prompt_on_stdin() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().join("my workspace");
        std::fs::create_dir_all(&ws).unwrap();
        let bin = fake_claude(tmp.path(), "exit 0");
        let prompt = "交接：demo\n\n\"quoted\" & 'brief'";

        let id = seed_claude_session(&bin, &ws.to_string_lossy(), prompt, Duration::from_secs(20))
            .unwrap();

        assert!(uuid::Uuid::parse_str(&id).is_ok());
        let read = |ext: &str| std::fs::read_to_string(format!("{bin}.{ext}")).unwrap();
        assert_eq!(
            read("args"),
            format!("-p\n--session-id\n{id}\n--tools\n{CLAUDE_SEED_TOOLS}\n--strict-mcp-config\n")
        );
        assert_eq!(read("stdin"), prompt);
        assert_eq!(
            Path::new(read("cwd").trim()),
            ws.canonicalize().unwrap().as_path()
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_seed_claude_session_reports_why_the_cli_failed() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().to_string_lossy().to_string();
        let seed = |bin: &str, prompt: &str| {
            seed_claude_session(bin, &ws, prompt, Duration::from_secs(20)).unwrap_err()
        };

        let on_stderr = fake_claude(tmp.path(), "echo 'Not logged in' >&2\nexit 3");
        assert_eq!(seed(&on_stderr, "x"), "claude -p: Not logged in");

        // A failed turn is reported on stdout; a warning on stderr is not the reason.
        let on_stdout = fake_claude(
            tmp.path(),
            "echo '⚠ connectors are disabled' >&2\necho 'Invalid API key · Please run /login'\nexit 1",
        );
        assert_eq!(
            seed(&on_stdout, "x"),
            "claude -p: Invalid API key · Please run /login"
        );

        let silent = fake_claude(tmp.path(), "exit 7");
        assert_eq!(seed(&silent, "x"), "claude -p exited with exit status: 7");

        // Exits without reading a prompt larger than a pipe buffer.
        let deaf = tmp.path().join("deaf");
        std::fs::write(&deaf, "#!/bin/sh\necho 'Not logged in' >&2\nexit 3\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&deaf, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(
            seed(&deaf.to_string_lossy(), &"x".repeat(1024 * 1024)),
            "claude -p: Not logged in"
        );

        // Fails while a process it started still holds its output open.
        let lingering = fake_claude(tmp.path(), "sleep 3 &\necho 'boom' >&2\nexit 1");
        let started = Instant::now();
        assert_eq!(seed(&lingering, "x"), "claude -p: boom");
        assert!(started.elapsed() < Duration::from_secs(2));

        let missing = tmp.path().join("no-such-claude");
        let err = seed(&missing.to_string_lossy(), "x");
        assert!(err.starts_with("spawn "), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn test_seed_claude_session_timeout_kills_what_the_cli_started() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().to_string_lossy().to_string();
        let hanging = fake_claude(tmp.path(), "sleep 30 &\necho $! > \"$0.child\"\nwait");

        let started = Instant::now();
        let err = seed_claude_session(&hanging, &ws, "x", Duration::from_secs(3)).unwrap_err();
        assert_eq!(err, "claude -p timed out after 3s");
        assert!(started.elapsed() < Duration::from_secs(10));

        let child_pid = std::fs::read_to_string(format!("{hanging}.child"))
            .expect("the fake CLI was killed before it recorded its child")
            .trim()
            .parse::<libc::pid_t>()
            .unwrap();
        // SAFETY: signal 0 only checks that the process exists.
        let alive = || unsafe { libc::kill(child_pid, 0) == 0 };
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!alive(), "the process the CLI started outlived the timeout");
    }

    #[test]
    fn test_workspace_trusted_in_follows_claude_trust_records() {
        let config = serde_json::json!({
            "projects": {
                "/Users/demo/code/app": { "hasTrustDialogAccepted": true },
                "/Users/demo/code/declined": { "hasTrustDialogAccepted": false },
                "/Users/demo/code/no-flag": {},
                "/Users/demo": { "hasTrustDialogAccepted": false },
                "C:/Users/demo/proj": { "hasTrustDialogAccepted": true }
            }
        });
        let trusted = |path: &str| workspace_trusted_in(&config, Path::new(path));

        assert!(trusted("/Users/demo/code/app"));
        assert!(trusted("/Users/demo/code/app/"));
        // A folder below a trusted one is trusted, as the CLI has it.
        assert!(trusted("/Users/demo/code/app/packages/web"));
        assert!(!trusted("/Users/demo/code/app-other"));
        assert!(!trusted("/Users/demo/code/declined"));
        assert!(!trusted("/Users/demo/code/no-flag"));
        assert!(!trusted("/Users/demo/code"));
        assert!(!trusted("/Users/demo"));
        assert!(!trusted("/"));

        assert!(!workspace_trusted_in(
            &serde_json::json!({}),
            Path::new("/Users/demo/code/app")
        ));
        assert!(!workspace_trusted_in(
            &serde_json::json!({ "projects": [] }),
            Path::new("/Users/demo/code/app")
        ));

        assert_eq!(trust_key("/Users/demo/code/app/"), "/Users/demo/code/app");
        assert_eq!(trust_key("/"), "/");
        // Windows spellings of the same folder compare equal to Claude's record.
        assert_eq!(
            trust_key(r"\\?\C:\Users\demo\proj").to_lowercase(),
            trust_key("C:/Users/demo/proj").to_lowercase()
        );
    }
}

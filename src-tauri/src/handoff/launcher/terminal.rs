//! Cross-platform terminal launcher, clipboard, deep-link, and child-process helpers.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::handoff::settings::TerminalPreference;

/// How long to wait, after a child exits, for the rest of its output. A process it left
/// behind can hold the pipe open, so this is not a wait for end of file.
const PIPE_GRACE: Duration = Duration::from_millis(300);

#[allow(dead_code)]
pub(crate) fn build_posix_cli_command(workspace_path: Option<&str>, bin: &str, args: &[&str]) -> String {
    let mut parts = Vec::new();
    if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
        parts.push(format!("cd {}", shell_quote(ws)));
    }
    let mut cmd_line = if bin.contains(' ') || bin.contains('/') {
        shell_quote(bin)
    } else {
        bin.to_string()
    };
    for arg in args {
        cmd_line.push(' ');
        cmd_line.push_str(&shell_quote(arg));
    }
    parts.push(cmd_line);
    parts.join(" && ")
}

#[allow(dead_code)]
fn shell_quote(s: &str) -> String {
    let escaped = s.replace('\'', "'\\''");
    format!("'{escaped}'")
}

#[allow(dead_code)]
pub(crate) fn build_windows_ps_command(workspace_path: Option<&str>, bin: &str, args: &[&str]) -> String {
    let mut parts = Vec::new();
    if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
        parts.push(format!("Set-Location -LiteralPath {}", ps_quote(ws)));
    }
    let mut invoke = format!("& {}", ps_quote(bin));
    for arg in args {
        invoke.push(' ');
        invoke.push_str(&ps_quote(arg));
    }
    parts.push(invoke);
    parts.join("; ")
}

#[allow(dead_code)]
fn ps_quote(s: &str) -> String {
    let escaped = s.replace('\'', "''");
    format!("'{escaped}'")
}

pub(crate) fn hide_windows_console(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

#[cfg(target_os = "macos")]
fn applescript_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ")
}

pub(crate) fn open_in_terminal(
    workspace_path: Option<&str>,
    bin: &str,
    args: &[&str],
    pref: TerminalPreference,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let shell_cmd = build_posix_cli_command(workspace_path, bin, args);
        let use_iterm = match pref {
            TerminalPreference::Iterm => true,
            TerminalPreference::Terminal => false,
            TerminalPreference::Auto => Path::new("/Applications/iTerm.app").exists(),
        };

        let escaped = applescript_escape(&shell_cmd);
        let script = if use_iterm {
            format!(
                r#"tell application "iTerm"
                activate
                try
                    tell current window
                        create tab with default profile
                        tell current session to write text "{escaped}"
                    end tell
                on error
                    create window with default profile
                    tell current session of current window to write text "{escaped}"
                end try
            end tell"#
            )
        } else {
            format!(
                r#"tell application "Terminal"
                activate
                do script "{escaped}"
            end tell"#
            )
        };

        let output = Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .output()
            .map_err(|e| format!("failed to run osascript: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("AppleScript launch failed: {stderr}"));
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = pref;
        let ps_cmd = build_windows_ps_command(workspace_path, bin, args);
        let mut wt = Command::new("wt.exe");
        if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
            wt.args(["-d", ws]);
        }
        wt.args(["powershell.exe", "-NoExit", "-Command", &ps_cmd]);
        if wt.spawn().is_ok() {
            return Ok(());
        }

        let mut fallback = Command::new("cmd");
        fallback.args([
            "/C",
            "start",
            "",
            "powershell.exe",
            "-NoExit",
            "-Command",
            &ps_cmd,
        ]);
        hide_windows_console(&mut fallback);
        fallback
            .spawn()
            .map_err(|e| format!("failed to open Windows terminal: {e}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = pref;
        let shell_cmd = build_posix_cli_command(workspace_path, bin, args);
        Command::new("x-terminal-emulator")
            .args(["-e", "sh", "-lc", &format!("{shell_cmd}; exec sh")])
            .spawn()
            .map_err(|e| format!("failed to launch terminal: {e}"))?;
        Ok(())
    }
}

pub(crate) fn open_url_or_path(target: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open")
            .arg(target)
            .status()
            .map_err(|e| format!("open {target} failed: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("open {target} exited with {status}"))
        }
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", target]);
        hide_windows_console(&mut cmd);
        let status = cmd
            .status()
            .map_err(|e| format!("start {target} failed: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("start {target} exited with {status}"))
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let status = Command::new("xdg-open")
            .arg(target)
            .status()
            .map_err(|e| format!("xdg-open {target} failed: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("xdg-open {target} exited with {status}"))
        }
    }
}

/// Percent-encode everything but RFC 3986 unreserved characters.
pub(crate) fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Open a deep link that has more than one query parameter. On Windows
/// `open_url_or_path` goes through `cmd.exe`, which would cut the URL at the first `&`.
pub(crate) fn open_deep_link(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("rundll32");
        cmd.args(["url.dll,FileProtocolHandler", url]);
        hide_windows_console(&mut cmd);
        let status = cmd
            .status()
            .map_err(|e| format!("open {url} failed: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("open {url} exited with {status}"))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        open_url_or_path(url)
    }
}

pub(crate) fn copy_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut child = Command::new("pbcopy")
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| format!("pbcopy spawn failed: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("pbcopy write failed: {e}"))?;
        }
        child.wait().map_err(|e| format!("pbcopy wait failed: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::InputEncoding = [System.Text.Encoding]::UTF8; [Console]::In.ReadToEnd() | Set-Clipboard",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        hide_windows_console(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("powershell Set-Clipboard spawn failed: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("clipboard write failed: {e}"))?;
        }
        child
            .wait()
            .map_err(|e| format!("clipboard wait failed: {e}"))?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let mut child = Command::new("wl-copy")
            .stdin(Stdio::piped())
            .spawn()
            .or_else(|_| {
                Command::new("xclip")
                    .args(["-selection", "clipboard"])
                    .stdin(Stdio::piped())
                    .spawn()
            })
            .map_err(|e| format!("clipboard tool unavailable: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("clipboard write failed: {e}"))?;
        }
        let _ = child.wait();
        Ok(())
    }
}

/// The tail of what a child writes to one of its pipes, collected on a thread.
struct PipeTail {
    buf: Arc<Mutex<Vec<u8>>>,
    closed: mpsc::Receiver<()>,
}

impl PipeTail {
    const KEEP: usize = 16 * 1024;

    fn collect(pipe: Option<impl Read + Send + 'static>) -> Self {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let (on_close, closed) = mpsc::channel();
        if let Some(mut pipe) = pipe {
            let buf = Arc::clone(&buf);
            std::thread::spawn(move || {
                let mut chunk = [0u8; 4096];
                loop {
                    match pipe.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            let Ok(mut buf) = buf.lock() else { break };
                            buf.extend_from_slice(&chunk[..n]);
                            if buf.len() > 2 * Self::KEEP {
                                let cut = buf.len() - Self::KEEP;
                                buf.drain(..cut);
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
                let _ = on_close.send(());
            });
        }
        Self { buf, closed }
    }

    /// The last line that says something, skipping blank lines and `⚠` warnings.
    fn last_line(&self) -> Option<String> {
        let _ = self.closed.recv_timeout(PIPE_GRACE);
        let buf = self.buf.lock().ok()?;
        String::from_utf8_lossy(&buf)
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with('⚠'))
            .map(|line| line.chars().take(160).collect())
    }
}

/// Kill `child` and what it started. On Unix this reaches the rest only when the child
/// was spawned as its own process group; on Windows `claude` can be a `.cmd` shim, whose
/// `cmd.exe` is not the CLI.
fn kill_process_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        // The child is not reaped yet, so its group id cannot have been reused.
        // SAFETY: `kill` takes no pointers.
        unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_windows_console(&mut cmd);
        let _ = cmd.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Wait for `child` to exit, killing it and what it started at `timeout`. A failure
/// carries the last line the process wrote to whichever of stdout and stderr is piped;
/// stdout first, where a CLI in print mode reports a turn that failed.
pub(crate) fn wait_with_timeout(
    mut child: Child,
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let stdout = PipeTail::collect(child.stdout.take());
    let stderr = PipeTail::collect(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                kill_process_tree(&mut child);
                return Err(format!("{what} timed out after {}s", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("waiting for {what} failed: {e}")),
        }
    };
    if status.success() {
        return Ok(());
    }
    Err(match stdout.last_line().or_else(|| stderr.last_line()) {
        Some(line) => format!("{what}: {line}"),
        None => format!("{what} exited with {status}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shell_quote_and_command_builder() {
        let cmd = build_posix_cli_command(
            Some("/Users/demo/my 'app'"),
            "claude",
            &["Read .ctxbaton/handoff.md"],
        );
        assert!(cmd.contains("cd '/Users/demo/my '\\''app'\\'''"));
        assert!(cmd.contains("claude 'Read .ctxbaton/handoff.md'"));

        let ps_cmd = build_windows_ps_command(
            Some(r"C:\Users\demo\my 'app'"),
            r"C:\Users\demo\AppData\Roaming\npm\claude.cmd",
            &["Read .ctxbaton/handoff.md"],
        );
        assert!(ps_cmd.contains("Set-Location -LiteralPath 'C:\\Users\\demo\\my ''app'''"));
        assert!(ps_cmd.contains(
            "& 'C:\\Users\\demo\\AppData\\Roaming\\npm\\claude.cmd' 'Read .ctxbaton/handoff.md'"
        ));
    }
}

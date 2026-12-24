//! Optional LLM semantic compression engine for Smart Handoff.
//! Supports OpenAI-compatible APIs, Anthropic Messages API, Google Gemini API, and local Ollama.

use std::time::Duration;

use serde_json::{json, Value};

use crate::handoff::redact::redacted_copy;
use crate::handoff::settings::{LlmProvider, LlmSettings};
use crate::handoff::HandoffTarget;
use crate::ucf::{truncate_utf8, EventRole, RepoSnapshot, SessionDetail};

const HANDOFF_SYSTEM_PROMPT: &str = r#"You are CtxBaton's Smart Handoff compression engine.
Your job is to distill an AI coding session into a crisp, high-signal Markdown handoff brief for another AI coding agent so it can resume seamlessly without re-reading raw chat logs.

Output strictly in clean Markdown with these 5 sections:
## 1. Core Goal & Constraints
## 2. Completed Work (Files & Key Symbols)
## 3. Rejected Approaches & Pitfalls (Crucial — prevent repeating mistakes)
## 4. Current Blockers / Latest Errors & Repo State
## 5. Concrete Next Steps

Rules:
- Preserve exact file paths, function/type names, commands, and error messages.
- Cut repetitive logs and verbose tool dumps.
- Keep the brief concise (typically 600–1500 words) and match the primary language used by the user in the session."#;

pub async fn compress_with_llm(
    settings: &LlmSettings,
    detail: &SessionDetail,
    repo_snapshot: Option<&RepoSnapshot>,
    target: HandoffTarget,
    custom_next_step: Option<&str>,
) -> Result<(String, String), String> {
    if settings.provider == LlmProvider::None {
        return Err("No LLM provider configured. Configure one in Settings to use AI compression.".to_string());
    }

    let user_prompt = compression_prompt(detail, repo_snapshot, target, custom_next_step);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| format!("http client error: {e}"))?;

    match settings.provider {
        LlmProvider::None => unreachable!(),
        LlmProvider::OpenaiCompatible => {
            let base = if settings.base_url.trim().is_empty() {
                "https://api.openai.com/v1"
            } else {
                settings.base_url.trim().trim_end_matches('/')
            };
            let model = if settings.model.trim().is_empty() {
                "gpt-4o-mini"
            } else {
                settings.model.trim()
            };
            if settings.api_key.trim().is_empty() {
                return Err("API Key is required for OpenAI-compatible provider.".to_string());
            }
            let url = format!("{base}/chat/completions");
            let resp = client
                .post(&url)
                .bearer_auth(settings.api_key.trim())
                .json(&json!({
                    "model": model,
                    "temperature": 0.2,
                    "messages": [
                        { "role": "system", "content": HANDOFF_SYSTEM_PROMPT },
                        { "role": "user", "content": user_prompt }
                    ]
                }))
                .send()
                .await
                .map_err(|e| format!("OpenAI request failed: {e}"))?;

            let status = resp.status();
            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid JSON response ({status}): {e}"))?;
            if !status.is_success() {
                return Err(format!("OpenAI API error ({status}): {body}"));
            }
            let content = body["choices"][0]["message"]["content"]
                .as_str()
                .ok_or_else(|| format!("Unexpected OpenAI response shape: {body}"))?;
            Ok((content.trim().to_string(), model.to_string()))
        }
        LlmProvider::Anthropic => {
            let base = if settings.base_url.trim().is_empty() {
                "https://api.anthropic.com"
            } else {
                settings.base_url.trim().trim_end_matches('/')
            };
            let model = if settings.model.trim().is_empty() {
                "claude-3-5-haiku-latest"
            } else {
                settings.model.trim()
            };
            if settings.api_key.trim().is_empty() {
                return Err("API Key is required for Anthropic provider.".to_string());
            }
            let url = format!("{base}/v1/messages");
            let resp = client
                .post(&url)
                .header("x-api-key", settings.api_key.trim())
                .header("anthropic-version", "2023-06-01")
                .json(&json!({
                    "model": model,
                    "max_tokens": 2048,
                    "system": HANDOFF_SYSTEM_PROMPT,
                    "messages": [
                        { "role": "user", "content": user_prompt }
                    ]
                }))
                .send()
                .await
                .map_err(|e| format!("Anthropic request failed: {e}"))?;

            let status = resp.status();
            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid JSON response ({status}): {e}"))?;
            if !status.is_success() {
                return Err(format!("Anthropic API error ({status}): {body}"));
            }
            let content = body["content"][0]["text"]
                .as_str()
                .ok_or_else(|| format!("Unexpected Anthropic response shape: {body}"))?;
            Ok((content.trim().to_string(), model.to_string()))
        }
        LlmProvider::Gemini => {
            let base = if settings.base_url.trim().is_empty() {
                "https://generativelanguage.googleapis.com/v1beta"
            } else {
                settings.base_url.trim().trim_end_matches('/')
            };
            let model = if settings.model.trim().is_empty() {
                "gemini-2.5-flash"
            } else {
                settings.model.trim()
            };
            if settings.api_key.trim().is_empty() {
                return Err("API Key is required for Gemini provider.".to_string());
            }
            // The key goes in a header: a URL ends up in error messages, proxies and logs.
            let url = format!("{base}/models/{model}:generateContent");
            let resp = client
                .post(&url)
                .header("x-goog-api-key", settings.api_key.trim())
                .json(&json!({
                    "systemInstruction": { "parts": [{ "text": HANDOFF_SYSTEM_PROMPT }] },
                    "contents": [{ "role": "user", "parts": [{ "text": user_prompt }] }],
                    "generationConfig": { "temperature": 0.2 }
                }))
                .send()
                .await
                .map_err(|e| format!("Gemini request failed: {e}"))?;

            let status = resp.status();
            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid JSON response ({status}): {e}"))?;
            if !status.is_success() {
                return Err(format!("Gemini API error ({status}): {body}"));
            }
            let content = body["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .ok_or_else(|| format!("Unexpected Gemini response shape: {body}"))?;
            Ok((content.trim().to_string(), model.to_string()))
        }
        LlmProvider::Ollama => {
            let base = if settings.base_url.trim().is_empty() {
                "http://127.0.0.1:11434"
            } else {
                settings.base_url.trim().trim_end_matches('/')
            };
            let model = if settings.model.trim().is_empty() {
                "qwen2.5-coder:7b"
            } else {
                settings.model.trim()
            };
            let url = format!("{base}/api/chat");
            let resp = client
                .post(&url)
                .json(&json!({
                    "model": model,
                    "stream": false,
                    "messages": [
                        { "role": "system", "content": HANDOFF_SYSTEM_PROMPT },
                        { "role": "user", "content": user_prompt }
                    ]
                }))
                .send()
                .await
                .map_err(|e| format!("Ollama request failed (is Ollama running at {base}?): {e}"))?;

            let status = resp.status();
            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid JSON response ({status}): {e}"))?;
            if !status.is_success() {
                return Err(format!("Ollama error ({status}): {body}"));
            }
            let content = body["message"]["content"]
                .as_str()
                .ok_or_else(|| format!("Unexpected Ollama response shape: {body}"))?;
            Ok((content.trim().to_string(), format!("ollama/{model}")))
        }
    }
}

/// The session content sent to the model, with secrets redacted first so nothing
/// secret-looking leaves the machine, whichever provider is configured.
pub(crate) fn compression_prompt(
    detail: &SessionDetail,
    repo_snapshot: Option<&RepoSnapshot>,
    target: HandoffTarget,
    custom_next_step: Option<&str>,
) -> String {
    let (detail, _) = redacted_copy(detail);
    build_compression_input(&detail, repo_snapshot, target, custom_next_step)
}

fn build_compression_input(
    detail: &SessionDetail,
    repo_snapshot: Option<&RepoSnapshot>,
    target: HandoffTarget,
    custom_next_step: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "Source IDE: {}\nTarget IDE: {}\nSession Title: {}\n",
        detail.session.source_tool.display_name(),
        target.display_name(),
        detail.session.title
    ));
    if let Some(ws) = &detail.session.workspace_path {
        out.push_str(&format!("Workspace: {ws}\n"));
    }
    if let Some(custom) = custom_next_step.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("User Explicit Next Step Override: {custom}\n"));
    }

    if !detail.artifacts.is_empty() {
        out.push_str("\n=== ARTIFACTS ===\n");
        for art in detail.artifacts.iter().take(4) {
            out.push_str(&format!("--- {} ({}) ---\n", art.name, art.path));
            if let Some(sum) = &art.summary {
                out.push_str(&format!("Summary: {sum}\n"));
            }
            if let Some(prev) = &art.content_preview {
                out.push_str(&truncate_utf8(prev, 2000));
                out.push('\n');
            }
        }
    }

    if let Some(snap) = repo_snapshot {
        out.push_str("\n=== LIVE GIT SNAPSHOT ===\n");
        if let Some(b) = &snap.git_branch {
            out.push_str(&format!("Branch: {b}\n"));
        }
        if !snap.git_status.is_empty() {
            out.push_str(&format!("Status:\n{}\n", snap.git_status));
        }
        if !snap.git_diff_stat.is_empty() {
            out.push_str(&format!("Diff Stat:\n{}\n", snap.git_diff_stat));
        }
    }

    out.push_str("\n=== SESSION TRANSCRIPT (SAMPLED) ===\n");
    let mut budget = 14_000usize;
    let total = detail.events.len();
    let start_idx = total.saturating_sub(40);
    for ev in &detail.events[start_idx..] {
        if budget == 0 {
            break;
        }
        let line = match ev.role {
            EventRole::User => format!("[USER]: {}\n", truncate_utf8(&ev.content, 800)),
            EventRole::Assistant => format!("[ASSISTANT]: {}\n", truncate_utf8(&ev.content, 900)),
            EventRole::Tool if ev.is_error => {
                format!("[TOOL_ERROR {}]: {}\n", ev.tool_name.as_deref().unwrap_or("tool"), truncate_utf8(&ev.content, 600))
            }
            EventRole::Tool => {
                if let Some(inp) = &ev.tool_input {
                    format!(
                        "[TOOL {}]: {}\n",
                        ev.tool_name.as_deref().unwrap_or("tool"),
                        truncate_utf8(inp, 240)
                    )
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        let len = line.len();
        out.push_str(&line);
        budget = budget.saturating_sub(len);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ucf::{Event, Session, SourceTool};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    const KEY: &str = "AIzaSyTEST-key-that-must-not-leak-0123456";

    fn detail() -> SessionDetail {
        SessionDetail {
            session: Session {
                id: "codex:s1".to_string(),
                native_id: "s1".to_string(),
                source_tool: SourceTool::Codex,
                workspace_path: None,
                git_branch: None,
                title: "Demo".to_string(),
                preview: "Demo".to_string(),
                model: None,
                created_at: 0,
                updated_at: 0,
                token_estimate: 0,
                message_count: 1,
                parent_session_id: None,
                is_archived: false,
                source_path: "/tmp/demo.jsonl".to_string(),
                source_mtime_ms: 0,
                source_size_bytes: 0,
            },
            events: vec![Event {
                seq: 1,
                role: EventRole::User,
                timestamp: None,
                content: "Summarise this".to_string(),
                tool_kind: None,
                tool_name: None,
                tool_input: None,
                is_error: false,
            }],
            artifacts: Vec::new(),
        }
    }

    fn gemini(base_url: String) -> LlmSettings {
        LlmSettings {
            provider: LlmProvider::Gemini,
            base_url,
            api_key: KEY.to_string(),
            model: "gemini-test".to_string(),
        }
    }

    /// Accept one HTTP request, answer with `body`, and return the raw request text.
    fn serve_once(status: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_ascii_lowercase();
                if let Some(head_end) = text.find("\r\n\r\n") {
                    let body_len = text[..head_end]
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if buf.len() >= head_end + 4 + body_len {
                        break;
                    }
                }
            }
            let resp = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
            String::from_utf8_lossy(&buf).to_string()
        });
        (base, handle)
    }

    fn run(settings: &LlmSettings) -> Result<(String, String), String> {
        tauri::async_runtime::block_on(compress_with_llm(
            settings,
            &detail(),
            None,
            HandoffTarget::Codex,
            None,
        ))
    }

    #[test]
    fn test_gemini_key_is_sent_as_header_not_in_url() {
        let (base, server) = serve_once(
            "200 OK",
            r#"{"candidates":[{"content":{"parts":[{"text":"brief"}]}}]}"#,
        );
        let (text, model) = run(&gemini(base)).unwrap();
        assert_eq!((text.as_str(), model.as_str()), ("brief", "gemini-test"));

        let request = server.join().unwrap();
        let request_line = request.lines().next().unwrap();
        assert_eq!(request_line, "POST /models/gemini-test:generateContent HTTP/1.1");
        assert!(request
            .lines()
            .any(|l| l.to_ascii_lowercase() == format!("x-goog-api-key: {}", KEY.to_ascii_lowercase())));
    }

    #[test]
    fn test_gemini_errors_do_not_contain_the_key() {
        // API-level error.
        let (base, server) = serve_once("400 Bad Request", r#"{"error":{"message":"bad model"}}"#);
        let err = run(&gemini(base)).unwrap_err();
        server.join().unwrap();
        assert!(err.contains("bad model"), "{err}");
        assert!(!err.contains(KEY), "{err}");

        // Nothing listening: reqwest puts the request URL in its own error message. (Behind a
        // system HTTP proxy this surfaces as a proxy error response instead; either way no key.)
        let closed = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", listener.local_addr().unwrap())
        };
        let err = run(&gemini(closed)).unwrap_err();
        assert!(!err.contains(KEY), "{err}");
    }
}

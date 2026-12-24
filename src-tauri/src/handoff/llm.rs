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
            let url = format!("{base}/models/{model}:generateContent?key={}", settings.api_key.trim());
            let resp = client
                .post(&url)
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

//! Keeps credentials out of anything that leaves the source tool: handoff briefs, the text
//! sent to an LLM for compression, and raw native transfers.
//!
//! Sessions routinely contain secrets (a pasted API key, an `.env` dump, an `Authorization`
//! header in tool output). The detectors below aim for precision: a missed secret is the
//! worse failure, but a brief riddled with false positives stops being useful, so each rule
//! matches either a recognisable credential format or a value assigned to a secret-looking
//! name that does not look like code or a placeholder.

use crate::ucf::SessionDetail;

pub const REDACTED: &str = "[REDACTED]";

/// Longest value considered when a secret-looking name is assigned something.
const MAX_VALUE_BYTES: usize = 512;

/// Replace every detected secret in `text` with [`REDACTED`]; returns the new text and how
/// many replacements were made.
pub fn redact_secrets(text: &str) -> (String, usize) {
    let spans = secret_spans(text);
    if spans.is_empty() {
        return (text.to_string(), 0);
    }
    (rebuild(text, &spans), spans.len())
}

/// Redact a copy of everything in a session that ends up in a brief, an LLM prompt or a
/// transferred transcript. Returns the copy and the number of secrets replaced.
pub fn redacted_copy(detail: &SessionDetail) -> (SessionDetail, usize) {
    let mut copy = detail.clone();
    let count = redact_detail(&mut copy);
    (copy, count)
}

pub fn redact_detail(detail: &mut SessionDetail) -> usize {
    let mut count = redact_in_place(&mut detail.session.title);
    count += redact_in_place(&mut detail.session.preview);
    for ev in &mut detail.events {
        count += redact_in_place(&mut ev.content);
        if let Some(input) = ev.tool_input.as_mut() {
            count += redact_in_place(input);
        }
    }
    for art in &mut detail.artifacts {
        if let Some(summary) = art.summary.as_mut() {
            count += redact_in_place(summary);
        }
        if let Some(preview) = art.content_preview.as_mut() {
            count += redact_in_place(preview);
        }
    }
    count
}

fn redact_in_place(text: &mut String) -> usize {
    let spans = secret_spans(text);
    if !spans.is_empty() {
        *text = rebuild(text, &spans);
    }
    spans.len()
}

fn rebuild(text: &str, spans: &[(usize, usize)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    for &(start, end) in spans {
        out.push_str(&text[pos..start]);
        out.push_str(REDACTED);
        pos = end;
    }
    out.push_str(&text[pos..]);
    out
}

/// Byte ranges of the secrets in `text`: sorted, non-overlapping, on char boundaries.
fn secret_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    private_key_blocks(text, &mut spans);
    prefixed_tokens(text, &mut spans);
    jwts(text, &mut spans);
    url_passwords(text, &mut spans);
    // ASCII lowercasing keeps byte offsets identical to `text`.
    let lower = text.to_ascii_lowercase();
    bearer_tokens(text, &lower, &mut spans);
    assigned_secrets(text, &lower, &mut spans);

    spans.retain(|&(s, e)| s < e && text.is_char_boundary(s) && text.is_char_boundary(e));
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (start, end) in spans {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// True when `idx` starts a word: nothing word-like directly before it.
fn at_word_start(bytes: &[u8], idx: usize) -> bool {
    idx == 0 || !is_word(bytes[idx - 1])
}

/// End of the run starting at `from` whose bytes all satisfy `allowed`.
fn run_end(bytes: &[u8], from: usize, allowed: impl Fn(u8) -> bool) -> usize {
    let mut end = from;
    while end < bytes.len() && allowed(bytes[end]) {
        end += 1;
    }
    end
}

// ── PEM private keys ────────────────────────────────────────────────────────────────────

fn private_key_blocks(text: &str, spans: &mut Vec<(usize, usize)>) {
    const BEGIN: &str = "-----BEGIN ";
    let mut from = 0;
    while let Some(rel) = text[from..].find(BEGIN) {
        let start = from + rel;
        let label_start = start + BEGIN.len();
        // The label ("RSA PRIVATE KEY", "OPENSSH PRIVATE KEY", ...) ends at the next dashes.
        let Some(label_len) = text[label_start..].find("-----").filter(|len| *len <= 40) else {
            from = label_start;
            continue;
        };
        let label = &text[label_start..label_start + label_len];
        if !label.ends_with("PRIVATE KEY") {
            from = label_start;
            continue;
        }
        let footer = format!("-----END {label}-----");
        let end = match text[label_start..].find(&footer) {
            Some(rel_end) => label_start + rel_end + footer.len(),
            // Cut off (truncated event): everything after the header is key material.
            None => text.len(),
        };
        spans.push((start, end));
        from = end;
    }
}

// ── Tokens with a recognisable prefix ───────────────────────────────────────────────────

struct TokenFormat {
    prefix: &'static str,
    /// Minimum length of what follows the prefix.
    min_body: usize,
    allowed: fn(u8) -> bool,
    /// Generic prefixes also need a digit in the body to tell them from ordinary words.
    needs_digit: bool,
}

const fn fmt(prefix: &'static str, min_body: usize) -> TokenFormat {
    TokenFormat {
        prefix,
        min_body,
        allowed: is_word,
        needs_digit: false,
    }
}

const TOKEN_FORMATS: &[TokenFormat] = &[
    // OpenAI, Anthropic (`sk-ant-`), OpenRouter (`sk-or-`), DeepSeek and other `sk-` keys.
    TokenFormat {
        prefix: "sk-",
        min_body: 20,
        allowed: is_word,
        needs_digit: true,
    },
    fmt("sk_live_", 16),
    fmt("sk_test_", 16),
    fmt("rk_live_", 16),
    fmt("rk_test_", 16),
    fmt("whsec_", 20),
    fmt("ghp_", 30),
    fmt("gho_", 30),
    fmt("ghu_", 30),
    fmt("ghs_", 30),
    fmt("ghr_", 30),
    fmt("github_pat_", 30),
    fmt("glpat-", 16),
    fmt("xoxb-", 16),
    fmt("xoxp-", 16),
    fmt("xoxa-", 16),
    fmt("xoxr-", 16),
    fmt("xoxs-", 16),
    fmt("AIza", 30),
    fmt("hf_", 30),
    fmt("npm_", 30),
    fmt("pypi-", 30),
];

fn prefixed_tokens(text: &str, spans: &mut Vec<(usize, usize)>) {
    let bytes = text.as_bytes();
    for format in TOKEN_FORMATS {
        for (start, _) in text.match_indices(format.prefix) {
            if !at_word_start(bytes, start) {
                continue;
            }
            let body_start = start + format.prefix.len();
            let end = run_end(bytes, body_start, format.allowed);
            let body = &bytes[body_start..end];
            if body.len() >= format.min_body
                && (!format.needs_digit || body.iter().any(u8::is_ascii_digit))
            {
                spans.push((start, end));
            }
        }
    }

    // AWS access key IDs: a fixed prefix plus exactly 16 upper-case letters or digits.
    for prefix in ["AKIA", "ASIA"] {
        for (start, _) in text.match_indices(prefix) {
            let body_start = start + prefix.len();
            let end = run_end(bytes, body_start, |b| b.is_ascii_uppercase() || b.is_ascii_digit());
            let stops_cleanly = end == bytes.len() || !is_word(bytes[end]);
            if at_word_start(bytes, start) && end - body_start == 16 && stops_cleanly {
                spans.push((start, end));
            }
        }
    }
}

// ── JSON Web Tokens ─────────────────────────────────────────────────────────────────────

fn jwts(text: &str, spans: &mut Vec<(usize, usize)>) {
    let bytes = text.as_bytes();
    for (start, _) in text.match_indices("eyJ") {
        if !at_word_start(bytes, start) {
            continue;
        }
        let mut pos = start;
        let mut segments = 0;
        loop {
            let seg_end = run_end(bytes, pos, is_word);
            if seg_end - pos < 10 {
                break;
            }
            segments += 1;
            pos = seg_end;
            if pos < bytes.len() && bytes[pos] == b'.' {
                pos += 1;
            } else {
                break;
            }
        }
        if segments >= 3 {
            spans.push((start, run_end(bytes, pos, is_word).max(pos)));
        }
    }
}

// ── Passwords embedded in URLs ──────────────────────────────────────────────────────────

fn url_passwords(text: &str, spans: &mut Vec<(usize, usize)>) {
    let bytes = text.as_bytes();
    for (scheme_end, _) in text.match_indices("://") {
        let authority = scheme_end + 3;
        // `user:password@host`: the userinfo ends at the last `@` before the path starts.
        let limit = (authority + 256).min(bytes.len());
        let mut at = None;
        for (idx, &b) in bytes[authority..limit].iter().enumerate() {
            match b {
                b'@' => at = Some(authority + idx),
                b'/' | b'?' | b'#' | b'"' | b'\'' | b'`' | b'<' | b'>' | b'\\' => break,
                b if b.is_ascii_whitespace() => break,
                _ => {}
            }
        }
        let Some(at) = at else { continue };
        let Some(colon) = bytes[authority..at].iter().position(|b| *b == b':') else {
            continue;
        };
        let pass_start = authority + colon + 1;
        let password = &bytes[pass_start..at];
        let placeholder = password.is_empty()
            || matches!(password[0], b'$' | b'<' | b'{' | b'%' | b'[')
            || password.iter().all(|b| matches!(b, b'*' | b'x' | b'X'));
        if !placeholder {
            spans.push((pass_start, at));
        }
    }
}

// ── `Bearer <token>` ────────────────────────────────────────────────────────────────────

fn is_credential_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-')
}

fn bearer_tokens(text: &str, lower: &str, spans: &mut Vec<(usize, usize)>) {
    let bytes = text.as_bytes();
    for (start, word) in lower.match_indices("bearer ") {
        if !at_word_start(bytes, start) {
            continue;
        }
        let token_start = run_end(bytes, start + word.len(), |b| b == b' ');
        let end = run_end(bytes, token_start, is_credential_char);
        let token = &bytes[token_start..end];
        if token.len() >= 20 && token.iter().any(u8::is_ascii_digit) {
            spans.push((token_start, end));
        }
    }
}

// ── Values assigned to secret-looking names ─────────────────────────────────────────────

fn is_name_char(b: u8) -> bool {
    is_word(b) || b == b'.'
}

#[derive(Clone, Copy, PartialEq)]
enum NameKind {
    /// Passwords are short and arbitrary, so they get looser value rules.
    Password,
    Credential,
    /// A name that merely ends in `key` (`GATEWAY_KEY`, `key`). Most such values are cache
    /// keys or column names, so only a long random-looking value counts.
    Key,
}

/// Classify a lower-cased identifier such as `openai_api_key`, `x-api-key` or `db.password`.
fn secret_name_kind(name: &str) -> Option<NameKind> {
    if name.len() > 64 {
        return None;
    }
    let flat: String = name
        .chars()
        .filter(|c| !matches!(c, '_' | '-' | '.'))
        .collect();
    if ["password", "passwd", "passphrase"].iter().any(|k| flat.contains(k)) || flat.ends_with("pwd")
    {
        return Some(NameKind::Password);
    }
    let credential = ["apikey", "secret", "accesskey", "privatekey", "credential", "authorization"]
        .iter()
        .any(|k| flat.contains(k))
        || ["token", "authkey", "signingkey", "encryptionkey"]
            .iter()
            .any(|k| flat.ends_with(k));
    if credential {
        return Some(NameKind::Credential);
    }
    (flat.ends_with("key") && !flat.contains("public") && !flat.contains("pubkey"))
        .then_some(NameKind::Key)
}

fn assigned_secrets(text: &str, lower: &str, spans: &mut Vec<(usize, usize)>) {
    let bytes = text.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        if !is_name_char(bytes[pos]) {
            pos += 1;
            continue;
        }
        let name_start = pos;
        pos = run_end(bytes, pos, is_name_char);
        let Some(kind) = secret_name_kind(&lower[name_start..pos]) else {
            continue;
        };
        let name = &bytes[name_start..pos];
        let shouting = name.iter().any(u8::is_ascii_uppercase)
            && name
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_');
        if let Some((start, end)) = assigned_value(text, lower, pos, kind, shouting) {
            spans.push((start, end));
            pos = pos.max(end);
        }
    }
}

/// Parse `<name> [:=] <value>` starting right after the name and return the value's range when
/// it looks like a real secret. Handles quoted keys and values, including JSON-escaped quotes.
fn assigned_value(
    text: &str,
    lower: &str,
    after_name: usize,
    kind: NameKind,
    shouting_name: bool,
) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let at = |i: usize| bytes.get(i).copied();
    let skip_blanks = |i: usize| run_end(bytes, i, |b| b == b' ' || b == b'\t');
    let mut pos = after_name;

    // Closing quote of a quoted key: `"api_key": ...` or `\"api_key\": ...`.
    if at(pos) == Some(b'\\') && at(pos + 1) == Some(b'"') {
        pos += 2;
    } else if matches!(at(pos), Some(b'"' | b'\'' | b'`')) {
        pos += 1;
    }
    pos = skip_blanks(pos);

    let separator = at(pos)?;
    if separator != b':' && separator != b'=' {
        return None;
    }
    pos += 1;
    let mut assigns = separator == b'=';
    match (separator, at(pos)) {
        (b'=', Some(b'=')) => return None, // a comparison, not an assignment
        (b'=', Some(b'>')) => pos += 1,
        (b':', Some(b'=')) => {
            // `NAME:=default` in shell and config templates
            assigns = true;
            pos += 1;
        }
        _ => {}
    }
    pos = skip_blanks(pos);

    // `Authorization: Bearer <token>` / `Basic <credentials>`.
    for scheme in ["bearer ", "basic "] {
        if lower[pos..].starts_with(scheme) {
            pos = skip_blanks(pos + scheme.len());
        }
    }

    let (quote, escaped) = if at(pos) == Some(b'\\') && at(pos + 1) == Some(b'"') {
        pos += 2;
        (Some(b'"'), true)
    } else if let Some(q @ (b'"' | b'\'' | b'`')) = at(pos) {
        pos += 1;
        (Some(q), false)
    } else {
        (None, false)
    };

    let start = pos;
    let limit = (start + MAX_VALUE_BYTES).min(n);
    let mut end = start;
    match quote {
        Some(q) => loop {
            if end >= limit {
                // Unterminated: fine at the very end of (truncated) text, otherwise not a value.
                if limit < n {
                    return None;
                }
                break;
            }
            let b = bytes[end];
            if b == b'\n' {
                return None;
            }
            let closes = if escaped {
                b == b'\\' && at(end + 1) == Some(q)
            } else {
                b == q
            };
            if closes {
                break;
            }
            end += 1;
        },
        None => {
            let ends_value = |b: u8| {
                b.is_ascii_whitespace()
                    || matches!(
                        b,
                        b',' | b';' | b')' | b'}' | b']' | b'"' | b'\'' | b'`' | b'\\' | b'&' | b'|' | b'<' | b'>'
                    )
            };
            end = run_end(&bytes[..limit], start, |b| !ends_value(b));
            if end == limit && limit < n {
                return None;
            }
        }
    }

    let env_style = shouting_name && assigns;
    let value = text.get(start..end)?;
    looks_like_secret(value, kind, quote.is_some(), env_style).then_some((start, end))
}

fn looks_like_secret(value: &str, kind: NameKind, quoted: bool, env_style: bool) -> bool {
    // Whitespace anywhere inside the quotes means prose (often text between two inline-code
    // spans), so check before trimming.
    let has_space = value.contains(char::is_whitespace);
    let value = value.trim();
    if value.is_empty() {
        return false;
    }
    // YAML tags such as `!env` or `!vault` introduce a reference, not a value.
    if let Some(tag) = value.strip_prefix('!')
        && !tag.is_empty()
        && tag.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return false;
    }
    let lower = value.to_ascii_lowercase();

    // References, paths, URLs and code rather than literal values.
    const REFERENCE_PREFIXES: &[&str] = &[
        "$", "<", "{", "%", "#", "[", "/", "./", "../", "~/", "process.env", "os.environ",
        "os.getenv", "getenv", "env.", "env[", "import.meta.env", "std::env", "system.getenv",
        "self.", "this.", "config.", "settings.", "secrets.", "vars.",
    ];
    if REFERENCE_PREFIXES.iter().any(|p| lower.starts_with(p))
        || lower.contains("://")
        || value.contains(['(', '[', '{'])
    {
        return false;
    }

    // Placeholders and type names.
    const PLACEHOLDERS: &[&str] = &[
        "null", "none", "nil", "true", "false", "undefined", "string", "str", "secret",
        "password", "token", "redacted",
    ];
    if PLACEHOLDERS.contains(&lower.as_str())
        || ["example", "placeholder", "xxxx", "****", "...", "…"]
            .iter()
            .any(|p| lower.contains(p))
        || (lower.contains("your") && ["key", "token", "secret", "password"].iter().any(|p| lower.contains(p)))
    {
        return false;
    }

    let has_digit = value.bytes().any(|b| b.is_ascii_digit());
    let has_alpha = value.bytes().any(|b| b.is_ascii_alphabetic());
    if value.bytes().all(|b| b.is_ascii_digit()) {
        return false; // a count, a port, an id
    }
    let len = value.len();

    match kind {
        NameKind::Password => {
            if quoted {
                !has_space && len >= 4
            } else if env_style {
                len >= 4
            } else {
                // `password=hunter2` in a log line is a literal; `password=pw` in a call is a
                // variable. Without quotes the only tell is a digit or a symbol.
                let has_symbol = value
                    .bytes()
                    .any(|b| b.is_ascii_punctuation() && !matches!(b, b'_' | b'.'));
                len >= 4 && (has_digit || has_symbol)
            }
        }
        NameKind::Credential => {
            if quoted {
                !has_space && len >= 12 && (has_digit || len >= 24)
            } else if env_style {
                // `API_KEY=test-gateway-key` is a stand-in; real keys carry digits or are long.
                len >= 8 && (has_digit || len >= 24)
            } else {
                len >= 16 && has_digit && has_alpha
            }
        }
        NameKind::Key => {
            let mixed_case = value.bytes().any(|b| b.is_ascii_uppercase())
                && value.bytes().any(|b| b.is_ascii_lowercase());
            // No `/` or `.`: object-storage keys and file paths are assigned to `key` too.
            !has_space
                && value.bytes().all(|b| is_word(b) || matches!(b, b'+' | b'='))
                && has_digit
                && has_alpha
                && ((len >= 20 && mixed_case) || len >= 32)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ucf::{ArtifactRef, Event, EventRole, Session, SourceTool};

    /// Fake credentials are assembled at runtime, so no literal in this file has the shape of
    /// a real key. Secret scanners (GitHub push protection among them) reject such literals.
    fn fake(prefix: &str, body: &str) -> String {
        format!("{prefix}{body}")
    }

    /// Assert that every listed secret is gone from the redacted text and the rest survives.
    fn assert_redacts(input: &str, secrets: &[&str], kept: &[&str]) {
        let (out, count) = redact_secrets(input);
        for secret in secrets {
            assert!(!out.contains(secret), "leaked `{secret}` in: {out}");
        }
        for keep in kept {
            assert!(out.contains(keep), "lost `{keep}` in: {out}");
        }
        assert_eq!(count, out.matches(REDACTED).count(), "count mismatch in: {out}");
        assert!(count >= 1, "nothing redacted in: {out}");
    }

    fn assert_untouched(input: &str) {
        let (out, count) = redact_secrets(input);
        assert_eq!((out.as_str(), count), (input, 0));
    }

    #[test]
    fn test_known_key_formats() {
        let openai = fake("sk-", "proj-AbCdEf0123456789AbCdEf0123456789AbCdEf01");
        let anthropic = fake("sk-", "ant-api03-AbCdEf0123456789_AbCdEf0123456789-AbCdEf");
        let google = fake("AI", "zaSyA1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q");
        let github = fake("gh", "p_0123456789abcdefghijABCDEFGHIJ012345");
        let aws = fake("AK", "IAIOSFODNN7EXAMPLE");
        let slack = fake("xox", "b-123456789012-abcdefghijklmnop");
        let input = format!(
            "I set {openai} then tried {anthropic}.\nGemini: {google}\ngh auth with {github}\naws {aws}, slack {slack}"
        );
        assert_redacts(
            &input,
            &[&openai, &anthropic, &google, &github, &aws, &slack].map(|s| s.as_str()),
            &["I set ", "then tried", "Gemini: ", "gh auth with", "aws ", ", slack "],
        );
        assert_eq!(redact_secrets(&input).1, 6);
    }

    #[test]
    fn test_private_keys_jwts_urls_and_bearer() {
        let pem = fake(
            "-----BEGIN RSA ",
            "PRIVATE KEY-----\nMIIEowIBAAKCAQEA7\nabcDEF123\n-----END RSA PRIVATE KEY-----",
        );
        assert_redacts(
            &format!("key file:\n{pem}\ndone"),
            &["MIIEowIBAAKCAQEA7", "abcDEF123", "BEGIN RSA"],
            &["key file:", "done"],
        );
        // Header survived truncation, footer did not.
        assert_redacts(
            &fake("-----BEGIN OPENSSH ", "PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAA"),
            &["b3BlbnNzaC1rZXktdjEAAAA"],
            &[],
        );
        // Public material is not a secret.
        assert_untouched("-----BEGIN CERTIFICATE-----\nMIIDdzCCAl+g\n-----END CERTIFICATE-----");
        assert_untouched("-----BEGIN PUBLIC KEY-----\nMIIBIjANBg\n-----END PUBLIC KEY-----");

        let jwt = fake(
            "eyJhbGciOiJIUzI1NiJ9.",
            "eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c",
        );
        assert_redacts(&format!("cookie session={jwt};"), &[&jwt], &["cookie session=", ";"]);

        assert_redacts(
            "DATABASE at postgres://app_user:S3cr3t!pass@db.internal:5432/prod",
            &["S3cr3t!pass"],
            &["postgres://app_user:", "@db.internal:5432/prod"],
        );
        assert_redacts(
            "redis://:p@ssw0rd@cache:6379/0",
            &["p@ssw0rd"],
            &["redis://:", "@cache:6379/0"],
        );
        assert_untouched("see https://example.com:8443/docs?mail=a@b.com and git@github.com:org/repo.git");
        assert_untouched("mysql://user:${DB_PASSWORD}@host/db");

        assert_redacts(
            "curl -H 'Authorization: Bearer abcdefghij0123456789klmnop' https://api.example.com",
            &["abcdefghij0123456789klmnop"],
            &["curl -H 'Authorization: Bearer ", "https://api.example.com"],
        );
        assert_untouched("Bearer tokens are sent in the Authorization header.");
    }

    #[test]
    fn test_assignments_to_secret_names() {
        // .env style
        assert_redacts(
            "export OPENAI_API_KEY=abcd1234efgh\nDB_PASSWORD=hunter2\nPORT=8080",
            &["abcd1234efgh", "hunter2"],
            &["export OPENAI_API_KEY=", "DB_PASSWORD=", "PORT=8080"],
        );
        // JSON, including JSON nested in a JSON string (tool arguments)
        assert_redacts(
            r#"{"api_key": "f3a9c1d2e4b5a6978877", "model": "gpt-x", "password":"p4ss"}"#,
            &["f3a9c1d2e4b5a6978877", "p4ss"],
            &[r#""model": "gpt-x""#, r#""api_key": ""#],
        );
        assert_redacts(
            r#"{"command":"curl -d '{\"client_secret\": \"9f8e7d6c5b4a39281706\"}' host"}"#,
            &["9f8e7d6c5b4a39281706"],
            &[r#"\"client_secret\": \""#, "host"],
        );
        // YAML, headers, code literals
        assert_redacts(
            "secret_key_base: 4f9a8b7c6d5e4f3a2b1c0d9e8f7a6b5c\nx-api-key: 0a1b2c3d4e5f6a7b8c9d",
            &["4f9a8b7c6d5e4f3a2b1c0d9e8f7a6b5c", "0a1b2c3d4e5f6a7b8c9d"],
            &["secret_key_base: ", "x-api-key: "],
        );
        assert_redacts(
            "Authorization: Basic dXNlcjpwYXNzd29yZDEyMw==",
            &["dXNlcjpwYXNzd29yZDEyMw=="],
            &["Authorization: Basic "],
        );
        assert_redacts(
            r#"let csrf_token = "a1b2c3d4e5f6g7h8";"#,
            &["a1b2c3d4e5f6g7h8"],
            &["let csrf_token = \"", "\";"],
        );
        // Log lines and query strings: lower-case names, no quotes.
        assert_redacts(
            "401 Unauthorized: db_password=hunter2 rejected; retry with pwd=p@ss!word&user=app",
            &["hunter2", "p@ss!word"],
            &["401 Unauthorized: db_password=", " rejected", "&user=app"],
        );
        // Names that only end in "key" need a long random-looking value.
        assert_redacts(
            "GATEWAY_KEY=QkxMiWKW1Jo6hr9FdUC9nBZn8 and {\"key\": \"AbCdEf0123456789GhIjKl\"}",
            &["QkxMiWKW1Jo6hr9FdUC9nBZn8", "AbCdEf0123456789GhIjKl"],
            &["GATEWAY_KEY=", " and {\"key\": \""],
        );
        // Config templates: the tag stays, the default after `:=` goes.
        assert_redacts(
            "password: !env REDIS_PASSWORD:=r3dis-pass\napi_key: !env LLM_API_KEY:=0a1b2c3d4e5f6a7b",
            &["r3dis-pass", "0a1b2c3d4e5f6a7b"],
            &["password: !env REDIS_PASSWORD:=", "api_key: !env LLM_API_KEY:="],
        );
        // Truncated right inside the value.
        assert_redacts(r#""access_token": "ya29.a0AfH6SMBx7"#, &["ya29.a0AfH6SMBx7"], &[]);
        // Non-ASCII text around and inside values does not break slicing.
        assert_redacts(
            "密码是 password=\"пароль42\"，请勿外传。API_KEY=密钥abcd1234",
            &["пароль42", "密钥abcd1234"],
            &["密码是 password=\"", "，请勿外传。"],
        );
    }

    #[test]
    fn test_code_and_placeholders_are_left_alone() {
        for input in [
            // names that merely contain the words
            "max_tokens: 2048, input_tokens: 500",
            r#""token_estimate": 1200, "session_token_ttl": 3600"#,
            // code, not literals
            "let token = generate_token(user_id);",
            "password = input(\"Password: \")",
            "db.connect(user=u, password=pw)",
            "login(username=args.user, password=args.password)",
            "const apiKey = process.env.OPENAI_API_KEY;",
            "api_key = os.environ[\"OPENAI_API_KEY\"]",
            "API_KEY=$(cat ~/.config/key)",
            "TOKEN=${GITHUB_TOKEN}",
            "if password == \"letmein\" { deny() }",
            "pub api_key: String,",
            "pub api_key: Option<String>,",
            "token: &str, secret: bool",
            // placeholders
            "OPENAI_API_KEY=your_api_key_here",
            "api_key: <YOUR_API_KEY>",
            "password: ********",
            "\"api_key\": \"sk-xxxxxxxxxxxxxxxxxxxxxxxx\"",
            "API_KEY=test-gateway-key",
            // names ending in "key" with ordinary values
            "cache_key = \"user:12345:profile:v2\"",
            "primary_key: id, sort_key = \"createdAt\", \"key\": \"Enter\"",
            "key = \"uploads/user_avatars/2026/12/IMG_20261224_0001.jpeg\"",
            "ssh_public_key: \"AAAAB3NzaC1yc2EAAAADAQABAAABAQC7vbqajDhA\"",
            // prose
            "输入 `ssh ember@localhost` 后会提示 `ember@localhost's password:`，然后按 `Enter` 继续",
            "`api_key:` is required and `token:` is optional",
            "Authorization: the request must include a token.",
            "The password must be at least 8 characters.",
            "secret: false",
            "secrets_file = \"config/secrets.yml\"",
            "\"credentials\": \"include\"",
            // identifiers that only resemble key prefixes
            "task-force-alpha-bravo-charlie-delta-1",
            "use the sk-learn pipeline",
            "commit 4f9a8b7c6d5e4f3a2b1c0d9e8f7a6b5c1d2e3f4a",
        ] {
            assert_untouched(input);
        }
    }

    #[test]
    fn test_redaction_is_idempotent_and_merges_overlaps() {
        let input = format!(
            "Authorization: Bearer abcdefghij0123456789klmnop and OPENAI_API_KEY={}",
            fake("sk-", "proj-AbCdEf0123456789AbCdEf01")
        );
        let (once, count) = redact_secrets(&input);
        assert_eq!(count, 2);
        assert_eq!(
            once,
            format!("Authorization: Bearer {REDACTED} and OPENAI_API_KEY={REDACTED}")
        );
        assert_eq!(redact_secrets(&once), (once.clone(), 0));
        assert_eq!(redact_secrets(&format!("postgres://u:{REDACTED}@h/db")).1, 0);
    }

    #[test]
    fn test_llm_prompt_is_built_from_redacted_content() {
        let key = fake("gh", "p_0123456789abcdefghijABCDEFGHIJ012345");
        let mut detail = sample_detail(&fake("sk-", "ant-api03-AbCdEf0123456789AbCdEf0123456789"));
        detail.events[0].content = format!("push with {key} then open a PR");
        let prompt = crate::handoff::llm::compression_prompt(
            &detail,
            None,
            crate::handoff::HandoffTarget::Codex,
            None,
        );
        assert!(prompt.contains(&format!("push with {REDACTED} then open a PR")));
        assert!(!prompt.contains(&key));
        assert!(!prompt.contains("sk-ant-"));
    }

    #[test]
    fn test_redact_detail_covers_everything_that_gets_exported() {
        let key = fake("sk-", "ant-api03-AbCdEf0123456789AbCdEf0123456789");
        let detail = sample_detail(&key);

        let (clean, count) = redacted_copy(&detail);
        assert_eq!(count, 6);
        assert!(!format!("{clean:?}").contains(&key));
        assert_eq!(clean.events[2].content, "Done, nothing sensitive here.");
        assert_eq!(clean.events[0].content, format!("use {REDACTED} please"));
        // The original is untouched: the local detail view still shows what was written.
        assert!(detail.events[0].content.contains(&key));
    }

    /// What the detectors hit in real local sessions, without printing any secret: the text
    /// just before each hit and the value's shape (letters as `a`, digits as `9`).
    /// `cargo test --release -- --ignored bench_redaction --nocapture`
    #[test]
    #[ignore]
    fn bench_redaction_on_real_sessions() {
        use std::collections::BTreeMap;
        let mut hits: BTreeMap<String, usize> = BTreeMap::new();
        let (mut sessions, mut texts, mut bytes, mut total) = (0usize, 0usize, 0usize, 0usize);
        let mut spent = std::time::Duration::ZERO;
        for adapter in crate::adapters::default_adapters() {
            let mut list = adapter.discover_sessions().unwrap_or_default();
            list.retain(|s| !s.source_path.starts_with("history:"));
            list.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
            for session in list.iter().take(40) {
                let Ok(detail) = adapter.load_detail(session, 400) else { continue };
                sessions += 1;
                let fields = detail.events.iter().flat_map(|e| {
                    std::iter::once(e.content.as_str()).chain(e.tool_input.as_deref())
                });
                for text in fields {
                    texts += 1;
                    bytes += text.len();
                    let started = std::time::Instant::now();
                    let spans = secret_spans(text);
                    spent += started.elapsed();
                    total += spans.len();
                    for (start, end) in spans {
                        // Name the value is assigned to, if it is one of ours; nothing else
                        // from the surrounding text is printed.
                        let before = text[..start].trim_end_matches(|c: char| {
                            c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '\\' | ':' | '=' | '>')
                        });
                        let name_start = before
                            .rfind(|c: char| !(c.is_ascii() && is_name_char(c as u8)))
                            .map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
                        let name = &before[name_start..];
                        let context = match secret_name_kind(&name.to_ascii_lowercase()) {
                            Some(_) => name.to_string(),
                            None => "(no secret name)".to_string(),
                        };
                        let mut shape = String::new();
                        for c in text[start..end].chars().take(24) {
                            let m = match c {
                                c if c.is_ascii_digit() => '9',
                                c if c.is_alphabetic() => 'a',
                                c if c.is_whitespace() => ' ',
                                c => c,
                            };
                            shape.push(m);
                        }
                        *hits
                            .entry(format!("{context} ⟦{shape}⟧ len={}", end - start))
                            .or_default() += 1;
                    }
                }
            }
        }
        println!(
            "REDACTION BENCH: sessions={sessions} texts={texts} mb={:.1} redactions={total} distinct={} time={}ms",
            bytes as f64 / 1_048_576.0,
            hits.len(),
            spent.as_millis()
        );
        let mut ranked: Vec<_> = hits.into_iter().collect();
        ranked.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (label, n) in ranked.iter().take(60) {
            println!("{n:>4}  {label}");
        }
    }

    /// A session with `key` in its title, a user message, a tool call and an artifact.
    fn sample_detail(key: &str) -> SessionDetail {
        let event = |role, content: &str, tool_input: Option<&str>| Event {
            seq: 0,
            role,
            timestamp: None,
            content: content.to_string(),
            tool_kind: None,
            tool_name: None,
            tool_input: tool_input.map(str::to_string),
            is_error: false,
        };
        SessionDetail {
            session: Session {
                id: "codex:s".to_string(),
                native_id: "s".to_string(),
                source_tool: SourceTool::Codex,
                workspace_path: Some("/repo/app".to_string()),
                git_branch: None,
                title: format!("use {key}"),
                preview: format!("use {key}"),
                model: None,
                created_at: 0,
                updated_at: 0,
                token_estimate: 0,
                message_count: 2,
                parent_session_id: None,
                is_archived: false,
                source_path: "/tmp/s.jsonl".to_string(),
                source_mtime_ms: 0,
                source_size_bytes: 0,
            },
            events: vec![
                event(EventRole::User, &format!("use {key} please"), None),
                event(
                    EventRole::Tool,
                    "Call `shell`",
                    Some(&format!(r#"{{"command":"export ANTHROPIC_API_KEY={key}"}}"#)),
                ),
                event(EventRole::Assistant, "Done, nothing sensitive here.", None),
            ],
            artifacts: vec![ArtifactRef {
                name: "notes.md".to_string(),
                path: "/tmp/notes.md".to_string(),
                summary: Some(format!("contains {key}")),
                updated_at: None,
                user_facing: true,
                content_preview: Some(format!("token: {key}")),
            }],
        }
    }
}

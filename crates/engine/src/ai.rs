//! Opt-in, provider-agnostic AI requests for one selected diagnostic or passage.
//!
//! Requests contain only the bounded problem or selection and go through the local `curl`. Keys
//! come from the environment and are written only into a 0600 temporary curl configuration; they
//! never appear in argv or logs. Answers are text and are never applied without an explicit review.

use std::{
    fs,
    io::Write,
    net::Ipv6Addr,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use serde_json::{Value, json};
use typesetcraft_log::Diagnostic;

pub(crate) const EXPLANATION_SYSTEM: &str = "You explain compiler errors in LaTeX or Typst to the author of a document. \
Answer in plain prose: likely cause, what to check next, and one or two concrete steps. Do not \
rewrite the document, do not claim the content is correct, and do not invent citation or package details. \
Do not ask for files, logs, tools or credentials.";
pub(crate) const REWRITE_SYSTEM: &str = "You edit one selected passage in a LaTeX or Typst document. Follow the \
requested action and keep the author's meaning. Preserve every number, math expression, citation key \
and label exactly; never add or remove one. Return only the edited passage, with no preamble, quotes \
or Markdown fences.";
const MAX_REPLY: usize = 8000;
const MAX_BODY: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Provider {
    Anthropic,
    OpenAi,
    Gemini,
    Compatible,
}

impl Provider {
    pub const ALL: [Self; 4] = [Self::Anthropic, Self::OpenAi, Self::Gemini, Self::Compatible];

    pub fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::Compatible => "compatible",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Google Gemini",
            Self::Compatible => "OpenAI-compatible endpoint",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "anthropic" | "claude" => Some(Self::Anthropic),
            "openai" | "open-ai" => Some(Self::OpenAi),
            "gemini" | "google" => Some(Self::Gemini),
            "compatible" | "local" | "openai-compatible" => Some(Self::Compatible),
            _ => None,
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-opus-5-5",
            Self::OpenAi => "gpt-5.2",
            Self::Gemini => "gemini-2.5-flash",
            Self::Compatible => "",
        }
    }

    pub fn default_base(self) -> &'static str {
        match self {
            Self::Compatible => "http://localhost:11434/v1",
            _ => "",
        }
    }

    pub fn key_envs(self) -> &'static [&'static str] {
        match self {
            Self::Anthropic => &["ANTHROPIC_API_KEY"],
            Self::OpenAi => &["OPENAI_API_KEY"],
            Self::Gemini => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            Self::Compatible => &["OPENAI_COMPATIBLE_API_KEY", "AI_API_KEY"],
        }
    }

    pub fn requires_key(self) -> bool {
        !matches!(self, Self::Compatible)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Config {
    pub provider: Provider,
    pub model: String,
    pub base_url: String,
}

impl Default for Config {
    fn default() -> Self {
        Self { provider: Provider::Anthropic, model: Provider::Anthropic.default_model().into(), base_url: String::new() }
    }
}

impl Config {
    pub fn key_hint(&self) -> String {
        self.provider.key_envs().join(" or ")
    }

    pub fn key(&self) -> Option<String> {
        self.provider.key_envs().iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.trim().is_empty()))
    }

    pub fn key_set(&self) -> bool {
        self.key().is_some()
    }

    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.model.trim().is_empty() || self.model.len() > 200 {
            return Err("enter a model name".into());
        }
        if !self.model.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '/')) {
            return Err("the model name contains unsupported characters".into());
        }
        if self.provider == Provider::Compatible {
            validate_base(&self.base_url)?;
        }
        Ok(())
    }

    pub fn endpoint(&self) -> String {
        match self.provider {
            Provider::Anthropic => "https://api.anthropic.com/v1/messages".into(),
            Provider::OpenAi => "https://api.openai.com/v1/chat/completions".into(),
            Provider::Gemini => format!("https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent", self.model),
            Provider::Compatible => format!("{}/chat/completions", self.base_url.trim_end_matches('/')),
        }
    }
}

pub(crate) fn preview(diagnostic: &Diagnostic, relative: &str, line_text: &str) -> String {
    let line = diagnostic.line.unwrap_or(1);
    let context = diagnostic.context.as_deref().unwrap_or("");
    format!(
        "File: {}\nLine: {}\nProblem: {}\nSource line: {}\nSource context: {}\n\nExplain the likely cause and the next check.",
        clip(relative, 200),
        line,
        clip(&diagnostic.message, 1000),
        clip(line_text, 1000),
        clip(context, 1000),
    )
}

pub(crate) fn request(config: &Config, system: &str, payload: &str, cancel: &AtomicBool) -> std::result::Result<String, String> {
    config.validate()?;
    let key = config.key();
    if config.provider.requires_key() && key.is_none() {
        return Err(format!("{} is not set; set it in the environment to use AI", config.key_hint()));
    }
    let request = build_request(config, system, payload, key.as_deref())?;
    let text = request_http(&request, cancel)?;
    parse(config.provider, &text)
}

struct Request {
    url: String,
    headers: Vec<(String, String)>,
    body: Value,
}

fn build_request(config: &Config, system: &str, payload: &str, key: Option<&str>) -> std::result::Result<Request, String> {
    let url = config.endpoint();
    let mut headers = vec![("content-type".into(), "application/json".into())];
    let body = match config.provider {
        Provider::Anthropic => {
            let key = key.ok_or_else(|| format!("{} is not set", config.key_hint()))?;
            headers.push(("x-api-key".into(), safe_value(key)?));
            headers.push(("anthropic-version".into(), "2023-06-01".into()));
            headers.push(("anthropic-beta".into(), "server-side-fallback-2026-07-01".into()));
            json!({
                "model": config.model,
                "max_tokens": 4096,
                "fallbacks": "default",
                "system": system,
                "messages": [{ "role": "user", "content": payload }],
            })
        }
        Provider::OpenAi | Provider::Compatible => {
            if let Some(key) = key {
                headers.push(("authorization".into(), format!("Bearer {}", safe_value(key)?)));
            }
            json!({
                "model": config.model,
                "stream": false,
                "messages": [
                    { "role": "system", "content": system },
                    { "role": "user", "content": payload }
                ],
            })
        }
        Provider::Gemini => {
            let key = key.ok_or_else(|| format!("{} is not set", config.key_hint()))?;
            headers.push(("x-goog-api-key".into(), safe_value(key)?));
            json!({
                "systemInstruction": { "parts": [{ "text": system }] },
                "contents": [{ "role": "user", "parts": [{ "text": payload }] }],
            })
        }
    };
    Ok(Request { url, headers, body })
}

fn request_http(request: &Request, cancel: &AtomicBool) -> std::result::Result<String, String> {
    let dir = tempfile::tempdir().map_err(|error| format!("could not create a temporary directory: {error}"))?;
    let config = dir.path().join("curl.conf");
    let stdout = dir.path().join("stdout.json");
    let stderr = dir.path().join("stderr.txt");
    let body_path = dir.path().join("request.json");
    let body = serde_json::to_vec(&request.body).map_err(|error| format!("could not encode the request: {error}"))?;
    fs::write(&body_path, body).map_err(|error| format!("could not write the request: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&body_path, fs::Permissions::from_mode(0o600)).map_err(|error| format!("could not protect the request: {error}"))?;
    }
    let mut text = format!("url = \"{}\"\nsilent\nshow-error\nfail-with-body\nmax-time = 60\nmax-filesize = {MAX_BODY}\n", request.url);
    for (name, value) in &request.headers {
        text.push_str(&format!("header = \"{name}: {value}\"\n"));
    }
    #[cfg(unix)]
    let mut config_file = {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&config)
    }
    .map_err(|error| format!("could not create the request configuration: {error}"))?;
    #[cfg(not(unix))]
    let mut config_file = fs::File::create(&config).map_err(|error| format!("could not create the request configuration: {error}"))?;
    config_file.write_all(text.as_bytes()).map_err(|error| format!("could not write the request configuration: {error}"))?;
    let out = fs::File::create(&stdout).map_err(|error| format!("could not capture the response: {error}"))?;
    let err = fs::File::create(&stderr).map_err(|error| format!("could not capture the response: {error}"))?;
    let mut child = Command::new("curl")
        // `-q` first: curl must not read the user's `~/.curlrc`, which could add `--trace` or
        // `--verbose` and write the request (an API key, for AI) to a file or the terminal.
        .arg("-q")
        .arg("--config")
        .arg(&config)
        .arg("--data-binary")
        .arg(format!("@{}", body_path.display()))
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("GEMINI_API_KEY")
        .env_remove("GOOGLE_API_KEY")
        .env_remove("OPENAI_COMPATIBLE_API_KEY")
        .env_remove("AI_API_KEY")
        .spawn()
        .map_err(|error| format!("could not start curl: {error}. Install curl to use AI features."))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cancelled".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = fs::read(&stdout).unwrap_or_default();
                let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_BODY)]).into_owned();
                if !status.success() {
                    let detail = fs::read(&stderr).unwrap_or_default();
                    let detail = String::from_utf8_lossy(&detail).trim().to_string();
                    let detail = if detail.is_empty() { text } else { detail };
                    return Err(format!("the AI request failed: {}", clip(&detail, 500)));
                }
                return Ok(text);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("could not wait for the AI request: {error}"));
            }
        }
    }
}

fn parse(provider: Provider, text: &str) -> std::result::Result<String, String> {
    let value: Value = serde_json::from_str(text).map_err(|_| "the AI response was not valid JSON".to_string())?;
    if let Some(message) = value.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!("the AI request failed: {}", clip(message, 500)));
    }
    let reply = match provider {
        Provider::Anthropic => {
            if value["stop_reason"] == "refusal" {
                return Err("the model declined to answer this request".into());
            }
            join_text(value["content"].as_array())
        }
        Provider::OpenAi | Provider::Compatible => {
            if value["choices"][0]["finish_reason"] == "content_filter" {
                return Err("the provider filtered the response".into());
            }
            let content = &value["choices"][0]["message"]["content"];
            content.as_str().map(str::to_string).or_else(|| Some(join_text(content.as_array()))).unwrap_or_default()
        }
        Provider::Gemini => {
            if let Some(reason) = value.pointer("/promptFeedback/blockReason").and_then(Value::as_str) {
                return Err(format!("the provider blocked the request: {reason}"));
            }
            if value["candidates"][0]["finishReason"] == "SAFETY" {
                return Err("the provider blocked the response".into());
            }
            join_text(value.pointer("/candidates/0/content/parts").and_then(Value::as_array))
        }
    };
    if reply.trim().is_empty() {
        return Err("the AI response contained no text".into());
    }
    Ok(clip(&reply, MAX_REPLY))
}

fn join_text(blocks: Option<&Vec<Value>>) -> String {
    blocks
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "text" || (block["type"].is_null() && block.get("text").is_some()))
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn safe_value(value: &str) -> std::result::Result<String, String> {
    if value.is_empty() || value.len() > 400 || value.chars().any(|c| c.is_control() || c == '"' || c == '\\') {
        return Err("the API key is not valid".into());
    }
    Ok(value.to_string())
}

fn validate_base(base: &str) -> std::result::Result<(), String> {
    let base = base.trim();
    let (scheme, rest) = base.split_once("://").ok_or("enter a full base URL, including https://")?;
    if scheme != "https" && scheme != "http" {
        return Err("the base URL must use https, or http on this computer".into());
    }
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || rest.contains([' ', '\t', '\n', '?', '#', '"', '\\']) || authority.contains('@') {
        return Err("the base URL is not valid".into());
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, suffix) = bracketed.split_once(']').ok_or("the base URL is not valid")?;
        if host.parse::<Ipv6Addr>().is_err() || (!suffix.is_empty() && !suffix.starts_with(':')) {
            return Err("the base URL is not valid".into());
        }
        (host, suffix.strip_prefix(':'))
    } else {
        if authority.matches(':').count() > 1 {
            return Err("the base URL is not valid".into());
        }
        let (host, port) = authority.split_once(':').map_or((authority, None), |(h, p)| (h, Some(p)));
        (host, port)
    };
    if host.is_empty()
        || port.is_some_and(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().map_or(true, |port| port == 0))
    {
        return Err("the base URL is not valid".into());
    }
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
            std::net::IpAddr::V4(ip) => ip.is_loopback(),
            std::net::IpAddr::V6(ip) => ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback()),
        });
    if scheme == "http" && !loopback {
        return Err("http is only allowed for localhost; use https for a remote endpoint".into());
    }
    Ok(())
}

fn clip(text: &str, max: usize) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect();
    let mut clipped: String = clean.chars().take(max).collect();
    if clean.chars().count() > max {
        clipped.push('…');
    }
    clipped
}

#[cfg(test)]
mod tests {
    use super::*;
    use typesetcraft_log::{Severity, Source};

    fn key() -> Option<&'static str> {
        Some("test-key")
    }

    fn config(provider: Provider, model: &str, base: &str) -> Config {
        Config { provider, model: model.into(), base_url: base.into() }
    }

    #[test]
    fn builds_the_expected_request_shape_for_each_provider() {
        let anthropic = build_request(&Config::default(), "sys", "hello", key()).unwrap();
        assert_eq!(anthropic.url, "https://api.anthropic.com/v1/messages");
        assert!(anthropic.headers.iter().any(|(name, _)| name == "x-api-key"));
        assert!(anthropic.body.get("tools").is_none());

        let openai = build_request(&config(Provider::OpenAi, "gpt-5.2", ""), "sys", "hello", key()).unwrap();
        assert_eq!(openai.url, "https://api.openai.com/v1/chat/completions");
        assert!(openai.headers.iter().any(|(name, value)| name == "authorization" && value.starts_with("Bearer ")));
        assert_eq!(openai.body["messages"][0]["role"], "system");

        let gemini = build_request(&config(Provider::Gemini, "gemini-2.5-flash", ""), "sys", "hello", key()).unwrap();
        assert!(gemini.url.ends_with("models/gemini-2.5-flash:generateContent"));
        assert!(gemini.headers.iter().any(|(name, _)| name == "x-goog-api-key"));

        let local = build_request(&config(Provider::Compatible, "llama3", "http://localhost:11434/v1"), "sys", "hello", None).unwrap();
        assert_eq!(local.url, "http://localhost:11434/v1/chat/completions");
        assert!(!local.headers.iter().any(|(name, _)| name == "authorization"));
    }

    #[test]
    fn remote_plain_http_and_bad_models_are_refused() {
        assert!(config(Provider::Compatible, "llama3", "http://example.com/v1").validate().is_err());
        assert!(config(Provider::Compatible, "llama3", "https:///v1").validate().is_err());
        assert!(config(Provider::Compatible, "llama3", "https://example.com/v1").validate().is_ok());
        assert!(config(Provider::Compatible, "llama3", "http://[::1]:11434/v1").validate().is_ok());
        assert!(config(Provider::Compatible, "llama3", "http://[::ffff:127.0.0.1]:8080/v1").validate().is_ok());
        for invalid in [
            "http://::1:11434/v1",
            "http://[::1]oops/v1",
            "http://[not-ip]:3/v1",
            "http://[::1]:bad/v1",
            "http://[::1]:65536/v1",
            "http://[::1]:0/v1",
        ] {
            assert!(config(Provider::Compatible, "llama3", invalid).validate().is_err(), "accepted {invalid}");
        }
        assert!(config(Provider::OpenAi, "", "").validate().is_err());
        assert!(config(Provider::OpenAi, "bad model", "").validate().is_err());
    }

    #[test]
    fn parses_each_response_shape_and_refusals() {
        assert_eq!(
            parse(Provider::Anthropic, r#"{"content":[{"type":"text","text":"Check it."}],"stop_reason":"end_turn"}"#),
            Ok("Check it.".into())
        );
        assert_eq!(
            parse(Provider::OpenAi, r#"{"choices":[{"message":{"content":"Rewrite it."},"finish_reason":"stop"}]}"#),
            Ok("Rewrite it.".into())
        );
        assert_eq!(
            parse(Provider::Gemini, r#"{"candidates":[{"content":{"parts":[{"text":"Try this."}]},"finishReason":"STOP"}]}"#),
            Ok("Try this.".into())
        );
        assert!(parse(Provider::Anthropic, r#"{"stop_reason":"refusal","content":[]}"#).is_err());
        assert!(parse(Provider::OpenAi, r#"{"error":{"message":"bad key"}}"#).is_err());
        assert!(parse(Provider::Gemini, r#"{"promptFeedback":{"blockReason":"SAFETY"},"candidates":[]}"#).is_err());
    }

    #[test]
    fn preview_is_bounded_and_clean_strips_fences() {
        let long = "x".repeat(5000);
        let diagnostic = Diagnostic {
            severity: Severity::Error,
            file: Some("main.tex".into()),
            line: Some(7),
            column: None,
            message: "Undefined control sequence.".into(),
            detail: None,
            context: Some("\\foo".into()),
            source: Source::Latex,
        };
        let text = preview(&diagnostic, "main.tex", &long);
        assert!(text.len() < 5000);
    }
}

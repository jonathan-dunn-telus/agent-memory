use crate::config::Config;
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod gemini;
pub mod omp;
pub mod opencode;
pub mod pi;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Adapter {
    Claude,
    Omp,
    Codex,
    OpenCode,
    Gemini,
    Pi,
    Antigravity,
}

impl Adapter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Omp => "omp",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Gemini => "gemini",
            Self::Pi => "pi",
            Self::Antigravity => "antigravity",
        }
    }

    pub fn parse(self, path: &Path, config: &Config) -> Result<Vec<ParsedSession>> {
        match self {
            Self::Claude => claude::parse(path),
            Self::Omp => omp::parse(path),
            Self::Codex => codex::parse(path, config),
            Self::OpenCode => opencode::parse(path),
            Self::Gemini => gemini::parse(path),
            Self::Pi => pi::parse(path),
            Self::Antigravity => antigravity::parse(path),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct SessionMeta {
    pub native_id: Option<String>,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub model: Option<String>,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}

impl SessionMeta {
    pub fn observe_time(&mut self, at: Option<i64>) {
        let Some(at) = at else { return };
        self.started_at = Some(self.started_at.map_or(at, |v| v.min(at)));
        self.ended_at = Some(self.ended_at.map_or(at, |v| v.max(at)));
    }
}

#[derive(Debug, Clone)]
pub struct Turn {
    pub uid: String,
    pub seq: i64,
    pub role: String,
    pub at: Option<i64>,
    pub body: String,
    pub thinking: String,
    pub tools: String,
}

#[derive(Debug, Clone)]
pub struct ParsedSession {
    pub meta: SessionMeta,
    pub turns: Vec<Turn>,
}

#[derive(Debug, Clone)]
pub enum Part {
    Text(String),
    Thinking(String),
    Tool(String),
}

pub fn split_parts(parts: Vec<Part>) -> (String, String, String) {
    let mut body = Vec::new();
    let mut thinking = Vec::new();
    let mut tools = Vec::new();
    for part in parts {
        match part {
            Part::Text(text) if !text.is_empty() => body.push(text),
            Part::Thinking(text) if !text.is_empty() => thinking.push(text),
            Part::Tool(text) if !text.is_empty() => tools.push(text),
            _ => {}
        }
    }
    (
        body.join("\n").trim().to_string(),
        thinking.join("\n").trim().to_string(),
        tools.join("\n").trim().to_string(),
    )
}

pub fn flatten_content(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(flatten_content)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(map) => {
            if let Some(text) = map.get("text").and_then(Value::as_str) {
                return text.to_string();
            }
            if let Some(content) = map.get("content") {
                return flatten_content(content);
            }
            serde_json::to_string(value).unwrap_or_default()
        }
        other => other.to_string(),
    }
}

pub fn content_parts(value: &Value) -> Vec<Part> {
    match value {
        Value::Null => Vec::new(),
        Value::String(s) => vec![Part::Text(s.clone())],
        Value::Array(items) => items.iter().flat_map(content_parts).collect(),
        Value::Object(map) => {
            let kind = map
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            match kind.as_str() {
                "text" | "input_text" | "output_text" => map
                    .get("text")
                    .and_then(Value::as_str)
                    .map(|s| vec![Part::Text(s.to_string())])
                    .unwrap_or_default(),
                "thinking" | "reasoning" => map
                    .get("thinking")
                    .or_else(|| map.get("text"))
                    .and_then(Value::as_str)
                    .map(|s| vec![Part::Thinking(s.to_string())])
                    .unwrap_or_default(),
                "tool_use" | "toolcall" | "tool_call" => {
                    let name = map.get("name").and_then(Value::as_str).unwrap_or("?");
                    let args = map
                        .get("input")
                        .or_else(|| map.get("arguments"))
                        .cloned()
                        .unwrap_or(Value::Object(Default::default()));
                    vec![Part::Tool(format!(
                        "[tool {name}] {}",
                        serde_json::to_string(&args).unwrap_or_default()
                    ))]
                }
                "tool_result" | "toolresult" => {
                    let content = map
                        .get("content")
                        .or_else(|| map.get("text"))
                        .map(flatten_content)
                        .unwrap_or_default();
                    vec![Part::Tool(format!("[result] {content}"))]
                }
                "tool" => {
                    let name = map.get("name").and_then(Value::as_str).unwrap_or("?");
                    let state = map.get("state").cloned().unwrap_or(Value::Null);
                    let args = state
                        .get("input")
                        .cloned()
                        .unwrap_or(Value::Object(Default::default()));
                    let result = state
                        .get("content")
                        .or_else(|| state.get("output"))
                        .map(flatten_content)
                        .unwrap_or_default();
                    let mut text = format!(
                        "[tool {name}] {}",
                        serde_json::to_string(&args).unwrap_or_default()
                    );
                    if !result.is_empty() {
                        text.push_str("\n[result] ");
                        text.push_str(&result);
                    }
                    vec![Part::Tool(text)]
                }
                _ => map
                    .get("text")
                    .and_then(Value::as_str)
                    .map(|s| vec![Part::Text(s.to_string())])
                    .unwrap_or_default(),
            }
        }
        _ => Vec::new(),
    }
}

pub fn title_from(text: &str) -> Option<String> {
    let cleaned = crate::util::clean_text(text);
    let (cleaned, _) = crate::redact::redact_text(&cleaned);
    let title = crate::util::one_line_title(&cleaned);
    if title.is_empty() {
        None
    } else {
        Some(title)
    }
}

pub fn fallback_uid(line: &str, lineno: usize) -> String {
    format!("line-{}-{}", lineno + 1, crate::util::hash_str(line))
}

impl std::str::FromStr for Adapter {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "claude" => Ok(Self::Claude),
            "omp" => Ok(Self::Omp),
            "codex" => Ok(Self::Codex),
            "opencode" => Ok(Self::OpenCode),
            "gemini" => Ok(Self::Gemini),
            "pi" => Ok(Self::Pi),
            "antigravity" => Ok(Self::Antigravity),
            _ => Err(()),
        }
    }
}

use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ExtraSource {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub sources: HashMap<String, bool>,
    pub paths: HashMap<String, String>,
    pub extra_sources: Vec<ExtraSource>,
    pub redact: bool,
    pub include_system: bool,
    pub max_body_chars: usize,
    pub max_thinking_chars: usize,
    pub max_tool_chars: usize,
    pub refresh_seconds: u64,
    pub max_results: usize,
}

impl Default for Config {
    fn default() -> Self {
        let sources = [
            "claude",
            "omp",
            "codex",
            "opencode",
            "gemini",
            "pi",
            "antigravity",
        ]
        .into_iter()
        .map(|name| (name.to_string(), true))
        .collect();
        Self {
            sources,
            paths: HashMap::new(),
            extra_sources: Vec::new(),
            redact: true,
            include_system: false,
            max_body_chars: 32_000,
            max_thinking_chars: 16_000,
            max_tool_chars: 8_000,
            refresh_seconds: 300,
            max_results: 10,
        }
    }
}

impl Config {
    pub fn load(home: &Path) -> Result<Self> {
        let path = home.join("config.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        let config: Config =
            serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
        Ok(config)
    }

    pub fn enabled(&self, name: &str) -> bool {
        *self.sources.get(name).unwrap_or(&true)
    }

    pub fn path(&self, name: &str) -> Option<&str> {
        self.paths.get(name).map(|s| s.as_str())
    }
}

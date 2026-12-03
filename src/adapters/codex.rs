use super::{
    content_parts, fallback_uid, flatten_content, split_parts, title_from, ParsedSession,
    SessionMeta, Turn,
};
use crate::config::Config;
use anyhow::Result;
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub fn parse(path: &Path, config: &Config) -> Result<Vec<ParsedSession>> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut meta = SessionMeta::default();
    let mut turns = Vec::new();
    let mut seq = 0i64;

    for (lineno, line) in reader.lines().enumerate() {
        let Ok(line) = line else { continue };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(object) = value.as_object() else {
            continue;
        };
        let kind = object.get("type").and_then(Value::as_str).unwrap_or("");
        let payload = object.get("payload").cloned().unwrap_or(Value::Null);
        let at = crate::util::to_ms(object.get("timestamp").unwrap_or(&Value::Null));

        match kind {
            "session_meta" => {
                meta.native_id = meta.native_id.or_else(|| {
                    payload
                        .get("id")
                        .or_else(|| payload.get("session_id"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
                meta.cwd = meta.cwd.or_else(|| {
                    payload
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
                meta.model = meta.model.or_else(|| {
                    payload
                        .get("model")
                        .or_else(|| payload.get("model_provider"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
                meta.observe_time(at);
                continue;
            }
            "turn_context" => {
                meta.model = meta.model.or_else(|| {
                    payload
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
                continue;
            }
            "response_item" => {}
            _ => continue,
        }

        let ptype = payload
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let role: String;
        let (mut body, mut thinking, mut tools) = (String::new(), String::new(), String::new());

        if ptype == "message" {
            role = payload
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            if (role == "developer" || role == "system") && !config.include_system {
                continue;
            }
            let (b, t, x) = split_parts(content_parts(
                payload.get("content").unwrap_or(&Value::Null),
            ));
            body = b;
            thinking = t;
            tools = x;
        } else if ptype == "reasoning" {
            thinking = payload
                .get("summary")
                .or_else(|| payload.get("content"))
                .map(flatten_content)
                .unwrap_or_default()
                .trim()
                .to_string();
            role = "assistant".to_string();
        } else if ptype.ends_with("_call") {
            let name = payload
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&ptype);
            let args = payload
                .get("arguments")
                .or_else(|| payload.get("input"))
                .or_else(|| payload.get("action"))
                .cloned()
                .unwrap_or(Value::Object(Default::default()));
            tools = format!(
                "[tool {name}] {}",
                serde_json::to_string(&args).unwrap_or_default()
            );
            role = "assistant".to_string();
        } else if ptype.ends_with("_output") {
            tools = format!(
                "[result] {}",
                payload
                    .get("output")
                    .or_else(|| payload.get("result"))
                    .map(flatten_content)
                    .unwrap_or_default()
            );
            role = "tool".to_string();
        } else {
            continue;
        }

        if body.is_empty() && thinking.is_empty() && tools.is_empty() {
            continue;
        }
        meta.observe_time(at);
        if meta.title.is_none() && role == "user" && !body.is_empty() {
            meta.title = title_from(&body);
        }
        seq += 1;
        let uid = payload
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| fallback_uid(&line, lineno));
        turns.push(Turn {
            uid,
            seq,
            role,
            at,
            body,
            thinking,
            tools,
        });
    }

    if meta.native_id.is_none() {
        meta.native_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string);
    }
    Ok(vec![ParsedSession { meta, turns }])
}

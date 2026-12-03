use super::{content_parts, split_parts, title_from, ParsedSession, SessionMeta, Turn};
use anyhow::Result;
use serde_json::Value;
use std::fs;
use std::path::Path;

pub fn parse(path: &Path) -> Result<Vec<ParsedSession>> {
    let text = fs::read_to_string(path)?;
    let value: Value = serde_json::from_str(&text)?;
    let (messages, mut meta) = match &value {
        Value::Array(items) => (
            items.clone(),
            SessionMeta {
                native_id: path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_string),
                ..Default::default()
            },
        ),
        Value::Object(map) => {
            let items = map
                .get("messages")
                .or_else(|| map.get("history"))
                .or_else(|| map.get("turns"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut meta = SessionMeta {
                native_id: map
                    .get("id")
                    .or_else(|| map.get("sessionId"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        path.file_stem()
                            .and_then(|s| s.to_str())
                            .map(str::to_string)
                    }),
                cwd: map
                    .get("cwd")
                    .or_else(|| map.get("directory"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                ..Default::default()
            };
            meta.title = map
                .get("title")
                .or_else(|| map.get("summary"))
                .and_then(Value::as_str)
                .and_then(title_from);
            (items, meta)
        }
        _ => return Ok(Vec::new()),
    };

    let mut turns = Vec::new();
    let mut seq = 0i64;
    for item in messages {
        let Some(object) = item.as_object() else {
            continue;
        };
        let mut role = object
            .get("role")
            .or_else(|| object.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        if role == "gemini" || role == "model" {
            role = "assistant".to_string();
        }
        let content = object
            .get("content")
            .or_else(|| object.get("parts"))
            .or_else(|| object.get("text"))
            .unwrap_or(&Value::Null);
        let (body, thinking, tools) = split_parts(content_parts(content));
        if body.is_empty() && thinking.is_empty() && tools.is_empty() {
            continue;
        }
        let at = crate::util::to_ms(
            object
                .get("timestamp")
                .or_else(|| object.get("time"))
                .unwrap_or(&Value::Null),
        );
        meta.observe_time(at);
        if meta.title.is_none() && role == "user" && !body.is_empty() {
            meta.title = title_from(&body);
        }
        seq += 1;
        turns.push(Turn {
            uid: object
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("gem-{seq}")),
            seq,
            role,
            at,
            body,
            thinking,
            tools,
        });
    }
    Ok(vec![ParsedSession { meta, turns }])
}

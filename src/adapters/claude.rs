use super::{
    content_parts, fallback_uid, split_parts, title_from, ParsedSession, SessionMeta, Turn,
};
use anyhow::Result;
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub fn parse(path: &Path) -> Result<Vec<ParsedSession>> {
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
        if kind == "summary" {
            if meta.title.is_none() {
                meta.title = object
                    .get("summary")
                    .or_else(|| object.get("title"))
                    .and_then(Value::as_str)
                    .and_then(title_from);
            }
            continue;
        }
        if kind != "user" && kind != "assistant" {
            continue;
        }
        let message = object.get("message").cloned().unwrap_or(Value::Null);
        let role = message
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or(kind)
            .to_string();
        let (body, thinking, tools) = split_parts(content_parts(
            message.get("content").unwrap_or(&Value::Null),
        ));
        if body.is_empty() && thinking.is_empty() && tools.is_empty() {
            continue;
        }
        meta.native_id = meta.native_id.or_else(|| {
            object
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        meta.cwd = meta.cwd.or_else(|| {
            object
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        meta.model = meta.model.or_else(|| {
            message
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        let at = crate::util::to_ms(object.get("timestamp").unwrap_or(&Value::Null));
        meta.observe_time(at);
        if meta.title.is_none() && role == "user" && !body.is_empty() {
            meta.title = title_from(&body);
        }
        seq += 1;
        let uid = object
            .get("uuid")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| fallback_uid(&line, lineno));
        let role = if role == "user" && body.is_empty() && !tools.is_empty() {
            "tool".to_string()
        } else {
            role
        };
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

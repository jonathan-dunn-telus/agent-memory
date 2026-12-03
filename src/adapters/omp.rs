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
        match object.get("type").and_then(Value::as_str).unwrap_or("") {
            "session" => {
                meta.native_id = meta
                    .native_id
                    .or_else(|| object.get("id").and_then(Value::as_str).map(str::to_string));
                meta.cwd = meta.cwd.or_else(|| {
                    object
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
            }
            "title" => {
                if meta.title.is_none() {
                    meta.title = object
                        .get("title")
                        .and_then(Value::as_str)
                        .and_then(title_from);
                }
            }
            "model_change" => {
                meta.model = meta.model.or_else(|| {
                    object
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
            }
            "message" => {
                let message = object.get("message").cloned().unwrap_or(Value::Null);
                let mut role = message
                    .get("role")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                let (mut body, thinking, mut tools) = split_parts(content_parts(
                    message.get("content").unwrap_or(&Value::Null),
                ));
                if role.eq_ignore_ascii_case("toolresult")
                    || role.eq_ignore_ascii_case("tool_result")
                    || role.eq_ignore_ascii_case("tool")
                {
                    if !body.is_empty() {
                        tools = if tools.is_empty() {
                            std::mem::take(&mut body)
                        } else {
                            format!("{tools}\n{}", std::mem::take(&mut body))
                        };
                    }
                    role = "tool".to_string();
                }
                if body.is_empty() && thinking.is_empty() && tools.is_empty() {
                    continue;
                }
                let at = crate::util::to_ms(object.get("timestamp").unwrap_or(&Value::Null));
                meta.cwd = meta.cwd.or_else(|| {
                    object
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
                meta.observe_time(at);
                if meta.title.is_none() && role == "user" && !body.is_empty() {
                    meta.title = title_from(&body);
                }
                seq += 1;
                let uid = object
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
            _ => {}
        }
    }

    if meta.native_id.is_none() {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("session");
        meta.native_id = Some(stem.rsplit('_').next().unwrap_or(stem).to_string());
    }
    Ok(vec![ParsedSession { meta, turns }])
}

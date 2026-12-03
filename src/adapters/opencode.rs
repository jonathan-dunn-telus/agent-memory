use super::{content_parts, split_parts, title_from, ParsedSession, SessionMeta, Turn};
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::Path;

pub fn parse(path: &Path) -> Result<Vec<ParsedSession>> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("open {}", path.display()))?;

    let mut stmt = match conn.prepare(
        "SELECT s.id, s.directory, s.title, s.model, s.time_created, s.time_updated, p.worktree
         FROM session_v2 s LEFT JOIN project p ON p.id = s.project_id
         ORDER BY s.time_created",
    ) {
        Ok(stmt) => stmt,
        Err(_) => conn.prepare(
            "SELECT id, directory, title, model, time_created, time_updated, NULL
             FROM session_v2 ORDER BY time_created",
        )?,
    };

    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, i64>(5)?,
            row.get::<_, Option<String>>(6)?,
        ))
    })?;

    let mut sessions = Vec::new();
    for row in rows {
        let (id, directory, title, model, created, updated, worktree) = row?;
        let mut meta = SessionMeta {
            native_id: Some(id.clone()),
            cwd: directory.or(worktree),
            title: title.as_deref().and_then(title_from),
            model,
            started_at: Some(created),
            ended_at: Some(updated),
        };

        let mut msg_stmt = conn.prepare(
            "SELECT id, type, seq, time_created, data FROM session_message
             WHERE session_id = ?1 ORDER BY seq",
        )?;
        let mut msg_rows = msg_stmt.query_map([&id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;

        let mut turns = Vec::new();
        for msg in &mut msg_rows {
            let (message_id, kind, seq, at, data) = msg?;
            let kind_lower = kind.to_ascii_lowercase();
            if kind_lower != "user" && kind_lower != "assistant" {
                continue;
            }
            let Ok(data) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            let (body, thinking, tools) = if kind_lower == "user" {
                (
                    data.get("text")
                        .and_then(Value::as_str)
                        .map(crate::util::clean_text)
                        .unwrap_or_default(),
                    String::new(),
                    String::new(),
                )
            } else {
                let (mut body, thinking, tools) =
                    split_parts(content_parts(data.get("content").unwrap_or(&Value::Null)));
                if body.is_empty() {
                    if let Some(text) = data.get("text").and_then(Value::as_str) {
                        body = crate::util::clean_text(text);
                    }
                }
                (body, thinking, tools)
            };
            if body.is_empty() && thinking.is_empty() && tools.is_empty() {
                continue;
            }
            if meta.title.is_none() && kind_lower == "user" && !body.is_empty() {
                meta.title = title_from(&body);
            }
            turns.push(Turn {
                uid: message_id,
                seq,
                role: kind_lower,
                at: Some(at),
                body,
                thinking,
                tools,
            });
        }
        meta.observe_time(Some(updated));
        sessions.push(ParsedSession { meta, turns });
    }
    Ok(sessions)
}

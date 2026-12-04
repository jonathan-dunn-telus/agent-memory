//! Antigravity keeps a local SQLite search index at
//! `~/.gemini/antigravity/conversation_summaries.db`. Conversation text is
//! stored in the FTS5 content table (`conversations_fts_content`); the
//! summaries table supplies title, workspace, and timestamps.
//!
//! The store is empty until Antigravity has recorded a conversation. A missing
//! or empty database is treated as "no sessions", not an error.
use super::{ParsedSession, SessionMeta, Turn};
use crate::util::to_ms_str;
use anyhow::{Context, Result};
use rusqlite::types::ValueRef;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Default)]
struct Summary {
    title: Option<String>,
    cwd: Option<String>,
    updated_at: Option<i64>,
}

fn text(value: ValueRef<'_>) -> Option<String> {
    match value {
        ValueRef::Text(bytes) => String::from_utf8(bytes.to_vec()).ok(),
        ValueRef::Integer(number) => Some(number.to_string()),
        ValueRef::Real(number) => Some(number.to_string()),
        _ => None,
    }
}

fn integer(value: ValueRef<'_>) -> Option<i64> {
    match value {
        ValueRef::Integer(number) => Some(number),
        ValueRef::Real(number) => Some(number as i64),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok()?.trim().parse().ok(),
        _ => None,
    }
}

fn workspace(value: Option<String>) -> Option<String> {
    let value = value?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(trimmed) {
        if let Some(first) = items.iter().find_map(Value::as_str) {
            return Some(first.to_string());
        }
    }
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed) {
        for key in ["workspace", "cwd", "path", "uri"] {
            if let Some(first) = map.get(key).and_then(Value::as_str) {
                return Some(first.to_string());
            }
        }
    }
    Some(trimmed.to_string())
}

fn summaries(conn: &Connection) -> HashMap<String, Summary> {
    let mut result = HashMap::new();
    let Ok(mut statement) = conn.prepare(
        "SELECT conversation_id, title, workspace_uris, last_modified_time \
         FROM conversation_summaries",
    ) else {
        return result;
    };
    let Ok(rows) = statement.query_map([], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            text(row.get_ref(3)?),
        ))
    }) else {
        return result;
    };
    for row in rows.flatten() {
        let (Some(id), title, workspace_uris, modified) = row else {
            continue;
        };
        result.insert(
            id,
            Summary {
                title: title.filter(|value| !value.trim().is_empty()),
                cwd: workspace(workspace_uris),
                updated_at: modified.as_deref().and_then(to_ms_str),
            },
        );
    }
    result
}

fn has_content(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM conversations_fts_content",
        [],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .unwrap_or(false)
}

pub fn parse(path: &Path) -> Result<Vec<ParsedSession>> {
    let conn = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
            | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .with_context(|| format!("open {}", path.display()))?;

    if !has_content(&conn) {
        return Ok(Vec::new());
    }
    let summaries = summaries(&conn);
    let mut statement = conn
        .prepare(
            "SELECT c0, c1, c4, c10, c11, c13, c14 \
             FROM conversations_fts_content ORDER BY c0, CAST(c1 AS INTEGER), c1",
        )
        .with_context(|| format!("read conversations from {}", path.display()))?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                text(row.get_ref(0)?),
                integer(row.get_ref(1)?),
                text(row.get_ref(2)?),
                text(row.get_ref(3)?),
                text(row.get_ref(4)?),
                text(row.get_ref(5)?),
                text(row.get_ref(6)?),
            ))
        })
        .with_context(|| format!("query conversations from {}", path.display()))?;

    let mut sessions: HashMap<String, ParsedSession> = HashMap::new();
    for row in rows.flatten() {
        let (Some(id), chunk, modified, title, workspace_uri, user, agent) = row else {
            continue;
        };
        let chunk = chunk.unwrap_or(0);
        let session = sessions.entry(id.clone()).or_insert_with(|| {
            let summary = summaries.get(&id);
            ParsedSession {
                meta: SessionMeta {
                    native_id: Some(id.clone()),
                    cwd: summary.and_then(|item| item.cwd.clone()),
                    title: summary.and_then(|item| item.title.clone()),
                    model: None,
                    started_at: summary.and_then(|item| item.updated_at),
                    ended_at: summary.and_then(|item| item.updated_at),
                },
                turns: Vec::new(),
            }
        });
        let row_at = modified.as_deref().and_then(to_ms_str);
        session.meta.observe_time(row_at);
        if session.meta.title.is_none() {
            session.meta.title = title.filter(|value| !value.trim().is_empty());
        }
        if session.meta.cwd.is_none() {
            session.meta.cwd = workspace(workspace_uri);
        }
        let mut add = |role: &str, body: Option<String>| {
            let Some(body) = body.filter(|value| !value.trim().is_empty()) else {
                return;
            };
            let seq = session.turns.len() as i64 + 1;
            session.turns.push(Turn {
                uid: format!("antigravity:{id}:{chunk}:{role}"),
                seq,
                role: role.to_string(),
                at: row_at,
                body,
                thinking: String::new(),
                tools: String::new(),
            });
        };
        add("user", user);
        add("assistant", agent);
    }

    let mut sessions: Vec<_> = sessions
        .into_values()
        .filter(|session| !session.turns.is_empty())
        .collect();
    sessions.sort_by_key(|session| session.meta.started_at.unwrap_or(i64::MAX));
    Ok(sessions)
}

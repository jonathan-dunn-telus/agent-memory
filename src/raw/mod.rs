//! Raw benchmark mode: per-session SQLite logs plus a synced global FTS5 index.
//!
//! This mirrors the Tardigrade `sessions` library used in
//! clavia-labs/agent-memory-benchmarks: verbatim turns live in
//! `raw/sessions/<index>_<id>.sqlite`, and `raw/index.sqlite` is a
//! watermark-synced view with `porter unicode61` FTS5.

mod ingest;
mod mcp;

pub use ingest::{ingest, IngestSummary};
pub use mcp::serve as serve_mcp;

use anyhow::{anyhow, Context, Result};
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OpenFlags};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const RAW_DIR: &str = "raw";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub max_list_results: usize,
    pub max_search_results: usize,
    pub max_read_turns: usize,
    pub max_sql_rows: usize,
    pub max_record_chars: usize,
    pub max_query_chars: usize,
    pub max_snippet_tokens: usize,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            max_list_results: 50,
            max_search_results: 25,
            max_read_turns: 60,
            max_sql_rows: 100,
            max_record_chars: 32_768,
            max_query_chars: 8_192,
            max_snippet_tokens: 32,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    pub session_id: String,
    pub session_index: i64,
    pub date: String,
    pub turn_count: i64,
    pub preview: String,
    #[serde(skip_serializing)]
    pub db_file: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListResult {
    pub total_sessions: i64,
    pub sessions: Vec<ListSession>,
    pub next_cursor: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSession {
    pub session_id: String,
    pub session_index: i64,
    pub date: String,
    pub turn_count: i64,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub session_id: String,
    pub session_index: i64,
    pub date: String,
    pub seq: i64,
    pub role: String,
    pub score: f64,
    pub snippet: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub hits: Vec<Hit>,
    pub more: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTurn {
    pub seq: i64,
    pub role: String,
    pub content: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadResult {
    pub session_id: String,
    pub session_index: i64,
    pub date: String,
    pub turn_count: i64,
    pub turns: Vec<ReadTurn>,
    pub more: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    pub text: String,
    pub truncated: bool,
    pub more_rows: bool,
}

pub fn root(home: &Path) -> PathBuf {
    home.join(RAW_DIR)
}

pub fn index_path(home: &Path) -> PathBuf {
    root(home).join("index.sqlite")
}

pub fn sessions_dir(home: &Path) -> PathBuf {
    root(home).join("sessions")
}

pub fn ensure_layout(home: &Path) -> Result<()> {
    fs::create_dir_all(sessions_dir(home))
        .with_context(|| format!("create {}", sessions_dir(home).display()))?;
    crate::util::chmod_private(&root(home), 0o700);
    Ok(())
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS files(
  path TEXT PRIMARY KEY,
  adapter TEXT NOT NULL,
  mtime_ns INTEGER NOT NULL,
  size INTEGER NOT NULL,
  sessions INTEGER NOT NULL DEFAULT 0,
  turns INTEGER NOT NULL DEFAULT 0,
  ingested_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS watermarks(
  session_id TEXT PRIMARY KEY,
  indexed_seq INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sessions(
  session_id TEXT PRIMARY KEY,
  session_index INTEGER NOT NULL,
  date TEXT NOT NULL,
  turn_count INTEGER NOT NULL,
  preview TEXT NOT NULL,
  db_file TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS turns(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id TEXT NOT NULL,
  session_index INTEGER NOT NULL,
  date TEXT NOT NULL,
  seq INTEGER NOT NULL,
  role TEXT NOT NULL,
  content TEXT NOT NULL,
  UNIQUE(session_id, seq)
);
CREATE VIRTUAL TABLE IF NOT EXISTS turns_fts USING fts5(
  content,
  content='turns',
  content_rowid='id',
  tokenize='porter unicode61'
);
"#;

pub fn open_index(home: &Path, write: bool) -> Result<Connection> {
    if write {
        ensure_layout(home)?;
    }
    let path = index_path(home);
    let conn = if write {
        let conn = Connection::open(&path)?;
        conn.pragma_update(None, "journal_mode", "OFF")?;
        conn.pragma_update(None, "synchronous", "OFF")?;
        conn.busy_timeout(Duration::from_secs(5))?;
        crate::util::chmod_private(&path, 0o600);
        conn
    } else {
        Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("open {}", path.display()))?
    };
    Ok(conn)
}

pub fn init_index(conn: &Connection, full: bool) -> Result<()> {
    if full {
        conn.execute_batch(
            "DROP TABLE IF EXISTS turns_fts;
             DROP TABLE IF EXISTS turns;
             DROP TABLE IF EXISTS sessions;
             DROP TABLE IF EXISTS watermarks;
             DROP TABLE IF EXISTS files;",
        )?;
    }
    conn.execute_batch(SCHEMA)?;
    Ok(())
}

pub fn reset(home: &Path) -> Result<()> {
    let root = root(home);
    if root.exists() {
        fs::remove_dir_all(&root).with_context(|| format!("remove {}", root.display()))?;
    }
    ensure_layout(home)?;
    Ok(())
}

fn date_from_ms(ms: Option<i64>) -> String {
    let Some(ms) = ms else {
        return "1970-01-01".to_string();
    };
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "1970-01-01".to_string())
}

pub(crate) fn session_date(meta: &crate::adapters::SessionMeta) -> String {
    date_from_ms(meta.started_at.or(meta.ended_at))
}

pub(crate) fn safe_name(sid: &str) -> String {
    sid.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect()
}

pub(crate) fn turn_content(turn: &crate::adapters::Turn) -> String {
    let mut parts = Vec::new();
    if !turn.body.is_empty() {
        parts.push(turn.body.clone());
    }
    if !turn.thinking.is_empty() {
        parts.push(format!("[thinking]\n{}", turn.thinking));
    }
    if !turn.tools.is_empty() {
        parts.push(format!("[tools]\n{}", turn.tools));
    }
    parts.join("\n\n")
}

pub(crate) fn clip(text: &str, max: usize) -> (String, bool) {
    if text.chars().count() <= max {
        return (text.to_string(), false);
    }
    (text.chars().take(max).collect(), true)
}

fn map_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRow> {
    Ok(SessionRow {
        session_id: row.get(0)?,
        session_index: row.get(1)?,
        date: row.get(2)?,
        turn_count: row.get(3)?,
        preview: row.get(4)?,
        db_file: row.get(5)?,
    })
}

pub fn list(
    home: &Path,
    from_date: Option<&str>,
    to_date: Option<&str>,
    cursor: Option<i64>,
    limit: Option<usize>,
    policy: &Policy,
) -> Result<ListResult> {
    let conn = open_index(home, false)?;
    let mut where_parts = Vec::new();
    let mut params: Vec<Value> = Vec::new();
    if let Some(from) = from_date {
        where_parts.push("date >= ?".to_string());
        params.push(Value::Text(from.to_string()));
    }
    if let Some(to) = to_date {
        where_parts.push("date <= ?".to_string());
        params.push(Value::Text(format!("{to}\u{ffff}")));
    }
    let clause = if where_parts.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", where_parts.join(" AND "))
    };
    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM sessions {clause}"),
        params_from_iter(params.iter()),
        |row| row.get(0),
    )?;
    let cursor = cursor.unwrap_or(0).max(0);
    let limit = limit
        .unwrap_or(policy.max_list_results)
        .min(policy.max_list_results);
    params.push(Value::Integer(limit as i64));
    params.push(Value::Integer(cursor));
    let sql = format!(
        "SELECT session_id, session_index, date, turn_count, preview
         FROM sessions {clause} ORDER BY session_index LIMIT ? OFFSET ?"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
        Ok(ListSession {
            session_id: row.get(0)?,
            session_index: row.get(1)?,
            date: row.get(2)?,
            turn_count: row.get(3)?,
            preview: row.get(4)?,
        })
    })?;
    let sessions = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let next_cursor = if cursor + (sessions.len() as i64) < total {
        Some(cursor + sessions.len() as i64)
    } else {
        None
    };
    Ok(ListResult {
        total_sessions: total,
        sessions,
        next_cursor,
    })
}

pub struct SearchOptions<'a> {
    pub query: &'a str,
    pub session_ids: &'a [String],
    pub from_date: Option<&'a str>,
    pub to_date: Option<&'a str>,
    pub role: Option<&'a str>,
    pub limit: Option<usize>,
}

pub fn search(home: &Path, options: &SearchOptions<'_>, policy: &Policy) -> Result<SearchResult> {
    if options.query.chars().count() > policy.max_query_chars {
        return Err(anyhow!(
            "query exceeds maxQueryChars {}",
            policy.max_query_chars
        ));
    }
    let conn = open_index(home, false)?;
    let mut where_parts = vec!["turns_fts MATCH ?".to_string()];
    let mut params: Vec<Value> = vec![Value::Text(options.query.to_string())];
    if !options.session_ids.is_empty() {
        let marks = vec!["?"; options.session_ids.len()].join(", ");
        where_parts.push(format!("t.session_id IN ({marks})"));
        for id in options.session_ids {
            params.push(Value::Text(id.clone()));
        }
    }
    if let Some(from) = options.from_date {
        where_parts.push("t.date >= ?".to_string());
        params.push(Value::Text(from.to_string()));
    }
    if let Some(to) = options.to_date {
        where_parts.push("t.date <= ?".to_string());
        params.push(Value::Text(format!("{to}\u{ffff}")));
    }
    if let Some(role) = options.role {
        where_parts.push("t.role = ?".to_string());
        params.push(Value::Text(role.to_string()));
    }
    let limit = options
        .limit
        .unwrap_or(policy.max_search_results)
        .min(policy.max_search_results);
    params.push(Value::Integer(limit as i64 + 1));
    let sql = format!(
        "SELECT t.session_id, t.session_index, t.date, t.seq, t.role,
                bm25(turns_fts) AS score,
                snippet(turns_fts, 0, '[', ']', '...', {tokens}) AS snippet
         FROM turns_fts
         JOIN turns t ON t.id = turns_fts.rowid
         WHERE {where}
         ORDER BY score
         LIMIT ?",
        tokens = policy.max_snippet_tokens,
        where = where_parts.join(" AND ")
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
        Ok(Hit {
            session_id: row.get(0)?,
            session_index: row.get(1)?,
            date: row.get(2)?,
            seq: row.get(3)?,
            role: row.get(4)?,
            score: row.get(5)?,
            snippet: row.get(6)?,
            truncated: false,
        })
    })?;
    let mut hits = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let more = hits.len() > limit;
    hits.truncate(limit);
    for hit in &mut hits {
        let (snippet, truncated) = clip(&hit.snippet, policy.max_record_chars);
        hit.snippet = snippet;
        hit.truncated = truncated;
    }
    Ok(SearchResult { hits, more })
}

pub fn read(
    home: &Path,
    session_id: &str,
    from_seq: Option<i64>,
    to_seq: Option<i64>,
    limit: Option<usize>,
    policy: &Policy,
) -> Result<ReadResult> {
    let index = open_index(home, false)?;
    let row = index
        .query_row(
            "SELECT session_id, session_index, date, turn_count, preview, db_file
             FROM sessions WHERE session_id=?1",
            [session_id],
            map_session,
        )
        .map_err(|_| anyhow!("unknown sessionId: {session_id}"))?;
    let db_path = sessions_dir(home).join(&row.db_file);
    let conn = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("open {}", db_path.display()))?;
    let from_seq = from_seq.unwrap_or(0).max(0);
    let to_seq = to_seq.unwrap_or(row.turn_count);
    let limit = limit
        .unwrap_or(policy.max_read_turns)
        .min(policy.max_read_turns);
    let mut stmt = conn.prepare(
        "SELECT seq, role, content FROM turns
         WHERE seq >= ?1 AND seq <= ?2 ORDER BY seq LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![from_seq, to_seq, limit as i64 + 1], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut raw_turns = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let more = raw_turns.len() > limit;
    raw_turns.truncate(limit);
    let mut remaining = policy.max_record_chars;
    let mut turns = Vec::new();
    for (seq, role, content) in raw_turns {
        let (content, truncated) = clip(&content, remaining.max(256));
        remaining = remaining.saturating_sub(content.chars().count());
        turns.push(ReadTurn {
            seq,
            role,
            content,
            truncated,
        });
    }
    Ok(ReadResult {
        session_id: row.session_id,
        session_index: row.session_index,
        date: row.date,
        turn_count: row.turn_count,
        turns,
        more,
    })
}

fn value_to_json(value: rusqlite::types::ValueRef<'_>) -> serde_json::Value {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(v) => serde_json::Value::from(v),
        ValueRef::Real(v) => serde_json::Value::from(v),
        ValueRef::Text(v) => serde_json::Value::from(String::from_utf8_lossy(v).to_string()),
        ValueRef::Blob(v) => serde_json::Value::from(format!("<{} bytes>", v.len())),
    }
}

pub fn sql(home: &Path, query: &str, policy: &Policy) -> Result<QueryResult> {
    let query = query.trim().trim_end_matches(';').trim();
    if query.chars().count() > policy.max_query_chars {
        return Err(anyhow!(
            "SQL exceeds maxQueryChars {}",
            policy.max_query_chars
        ));
    }
    let lower = query.to_ascii_lowercase();
    if !(lower.starts_with("select") || lower.starts_with("with")) {
        return Err(anyhow!("only read-only SELECT or WITH queries are allowed"));
    }
    let conn = open_index(home, false)?;
    let mut stmt = conn.prepare(query)?;
    let columns: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = stmt.query([])?;
    let mut out_rows = Vec::new();
    let mut more_rows = false;
    while let Some(row) = rows.next()? {
        if out_rows.len() >= policy.max_sql_rows {
            more_rows = true;
            break;
        }
        let mut object = serde_json::Map::new();
        for (index, column) in columns.iter().enumerate() {
            object.insert(column.clone(), value_to_json(row.get_ref(index)?));
        }
        out_rows.push(serde_json::Value::Object(object));
    }
    let serialized = serde_json::json!({"columns": columns, "rows": out_rows}).to_string();
    let (text, truncated) = clip(&serialized, policy.max_record_chars);
    Ok(QueryResult {
        text,
        truncated,
        more_rows,
    })
}

pub fn stats(home: &Path) -> Result<String> {
    let conn = open_index(home, false)?;
    let sessions: i64 = conn.query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))?;
    let turns: i64 = conn.query_row("SELECT COUNT(*) FROM turns", [], |row| row.get(0))?;
    let size = fs::metadata(index_path(home)).map(|m| m.len()).unwrap_or(0);
    Ok(format!(
        "mode: raw\nindex: {}\nsize: {:.1} MB\nsessions: {}\nturns: {}",
        index_path(home).display(),
        size as f64 / 1e6,
        sessions,
        turns
    ))
}

pub fn timed<T>(f: impl FnOnce() -> Result<T>) -> Result<(T, Duration)> {
    let start = Instant::now();
    let value = f()?;
    Ok((value, start.elapsed()))
}

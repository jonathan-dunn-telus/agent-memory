use crate::adapters::Turn;
use crate::db::Database;
use crate::util::{fmt_count, fmt_ms, parse_since, truncate};
use anyhow::{anyhow, Result};
use rusqlite::params_from_iter;
use rusqlite::types::Value;
use serde::Serialize;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub sid: String,
    pub harness: String,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub seq: i64,
    pub role: String,
    pub at: Option<i64>,
    pub snippet: Option<String>,
    pub score: f64,
    pub turns: i64,
}

pub struct SearchOptions<'a> {
    pub query: &'a str,
    pub harness: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub since: Option<&'a str>,
    pub limit: usize,
}

static TOKEN_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r#"[^\s"'()]+"#).unwrap());

pub fn build_match(query: &str, mode: &str) -> Result<String> {
    let tokens: Vec<&str> = TOKEN_RE
        .find_iter(query)
        .map(|m| m.as_str())
        .filter(|token| token.chars().count() >= 2)
        .take(16)
        .collect();
    if tokens.is_empty() {
        return Err(anyhow!("query has no searchable terms"));
    }
    let joiner = if mode == "or" { " OR " } else { " " };
    Ok(tokens
        .iter()
        .map(|token| format!("\"{}\"", token.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(joiner))
}

fn cwd_filter(cwd: &str) -> (String, Vec<Value>) {
    let base = cwd.trim_end_matches(['/', '\\']);
    let sql = "(s.cwd = ? OR s.cwd LIKE ? OR s.cwd LIKE ?)".to_string();
    let params = vec![
        Value::Text(base.to_string()),
        Value::Text(format!("{base}/%")),
        Value::Text(format!("{base}\\%")),
    ];
    (sql, params)
}

pub fn search(db: &Database, options: &SearchOptions<'_>) -> Result<Vec<SearchHit>> {
    let limit = options.limit.clamp(1, 50);
    let mut hits = Vec::new();
    for mode in ["and", "or"] {
        let expression = build_match(options.query, mode)?;
        let mut where_parts = vec!["s.deleted=0".to_string()];
        let mut params = vec![Value::Text(expression)];
        if let Some(harness) = options.harness {
            where_parts.push("s.harness = ?".to_string());
            params.push(Value::Text(harness.to_string()));
        }
        if let Some(cwd) = options.cwd {
            let (sql, extra) = cwd_filter(cwd);
            where_parts.push(sql);
            params.extend(extra);
        }
        if let Some(since_ms) = parse_since(options.since) {
            where_parts.push("t.at >= ?".to_string());
            params.push(Value::Integer(since_ms));
        }
        params.push(Value::Integer((limit * 20).min(400) as i64));
        let sql = format!(
            "SELECT t.id, t.session_key, t.seq, t.role, t.at,
                    snippet(turns_fts, -1, '»', '«', ' … ', 24) AS snip,
                    bm25(turns_fts, 1.0, 0.5, 0.35) AS score,
                    s.sid, s.harness, s.cwd, s.title, s.turns
             FROM turns_fts
             JOIN turns t ON t.id = turns_fts.rowid
             JOIN sessions s ON s.key = t.session_key
             WHERE turns_fts MATCH ? AND {}
             ORDER BY score ASC LIMIT ?",
            where_parts.join(" AND ")
        );
        let mut stmt = db.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
            Ok(SearchHit {
                sid: row.get(7)?,
                harness: row.get(8)?,
                cwd: row.get(9)?,
                title: row.get(10)?,
                seq: row.get(2)?,
                role: row.get(3)?,
                at: row.get(4).ok(),
                snippet: row.get(5).ok(),
                score: row.get(6)?,
                turns: row.get(11)?,
            })
        });
        match rows {
            Ok(rows) => {
                for hit in rows {
                    hits.push(hit?);
                }
                if !hits.is_empty() || mode == "or" {
                    break;
                }
            }
            Err(_) if mode == "and" => continue,
            Err(error) => return Err(error.into()),
        }
    }

    let mut grouped: Vec<(String, Vec<SearchHit>)> = Vec::new();
    for hit in hits {
        if let Some((_, group)) = grouped.iter_mut().find(|(sid, _)| sid == &hit.sid) {
            if group.len() < 2 {
                group.push(hit);
            }
        } else {
            if grouped.len() >= limit {
                break;
            }
            grouped.push((hit.sid.clone(), vec![hit]));
        }
    }
    Ok(grouped.into_iter().flat_map(|(_, hits)| hits).collect())
}

pub fn format_hits(hits: &[SearchHit], limit: usize, for_mcp: bool) -> String {
    if hits.is_empty() {
        return "No matching sessions. Try fewer or broader terms.".to_string();
    }
    let mut grouped: Vec<(&str, Vec<&SearchHit>)> = Vec::new();
    for hit in hits {
        if let Some((_, group)) = grouped.iter_mut().find(|(sid, _)| *sid == hit.sid) {
            if group.len() < 2 {
                group.push(hit);
            }
        } else if grouped.len() < limit {
            grouped.push((&hit.sid, vec![hit]));
        }
    }
    let mut lines = Vec::new();
    for (index, (sid, group)) in grouped.iter().enumerate() {
        let first = group[0];
        lines.push(format!("{}. {}", index + 1, sid));
        lines.push(format!(
            "   {}  ·  {}  ·  {} turns",
            fmt_ms(first.at),
            first.cwd.as_deref().unwrap_or("?"),
            fmt_count(first.turns)
        ));
        if let Some(title) = &first.title {
            lines.push(format!("   {}", truncate(title, 160)));
        }
        for hit in group {
            let snippet = hit
                .snippet
                .as_deref()
                .unwrap_or("")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            lines.push(format!(
                "   › {} #{}  {}",
                hit.role,
                hit.seq,
                truncate(&snippet, 320)
            ));
        }
        let start = (group[0].seq - 2).max(1);
        let end = start + 14;
        if for_mcp {
            lines.push(format!(
                "   read(session=\"{}\", from_seq={}, to_seq={})",
                sid, start, end
            ));
            lines.push(String::new());
        } else {
            lines.push(format!(
                "   read: agent-memory read {} --from {} --to {}",
                sid, start, end
            ));
        }
    }
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

#[derive(Debug, Clone)]
pub struct SessionRow {
    pub key: String,
    pub sid: String,
    pub harness: String,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub turns: i64,
}

pub fn resolve_session(db: &Database, session: &str) -> Result<SessionRow> {
    let map = |row: &rusqlite::Row<'_>| {
        Ok(SessionRow {
            key: row.get(0)?,
            sid: row.get(1)?,
            harness: row.get(2)?,
            cwd: row.get(3)?,
            title: row.get(4)?,
            turns: row.get(5)?,
        })
    };
    if let Ok(row) = db.conn.query_row(
        "SELECT key,sid,harness,cwd,title,turns FROM sessions WHERE sid=?1 OR key=?1",
        [session],
        map,
    ) {
        return Ok(row);
    }
    let pattern = format!("%{session}%");
    let mut stmt = db.conn.prepare(
        "SELECT key,sid,harness,cwd,title,turns FROM sessions
         WHERE sid LIKE ?1 OR key LIKE ?1 ORDER BY ended_at DESC LIMIT 6",
    )?;
    let rows: Vec<SessionRow> = stmt
        .query_map([&pattern], map)?
        .filter_map(Result::ok)
        .collect();
    match rows.len() {
        1 => Ok(rows.into_iter().next().unwrap()),
        0 => Err(anyhow!("session not found: {session}")),
        _ => Err(anyhow!(
            "ambiguous session {session:?}; candidates:\n{}",
            rows.iter()
                .map(|row| format!("  {}", row.sid))
                .collect::<Vec<_>>()
                .join("\n")
        )),
    }
}

pub fn read_session(
    db: &Database,
    session: &str,
    from_seq: i64,
    to_seq: i64,
    max_chars: usize,
) -> Result<String> {
    let session = resolve_session(db, session)?;
    let from_seq = from_seq.max(1);
    let to_seq = if to_seq <= 0 { from_seq + 14 } else { to_seq };
    let mut stmt = db.conn.prepare(
        "SELECT seq,role,at,body,thinking,tools FROM turns
         WHERE session_key=?1 AND seq>=?2 AND seq<=?3 ORDER BY seq LIMIT 200",
    )?;
    let turns: Vec<Turn> = stmt
        .query_map(rusqlite::params![session.key, from_seq, to_seq], |row| {
            Ok(Turn {
                uid: String::new(),
                seq: row.get(0)?,
                role: row.get(1)?,
                at: row.get(2).ok(),
                body: row.get(3)?,
                thinking: row.get(4)?,
                tools: row.get(5)?,
            })
        })?
        .filter_map(Result::ok)
        .collect();
    if turns.is_empty() {
        return Ok(format!(
            "No turns in {} between seq {} and {} (session has {} turns).",
            session.sid, from_seq, to_seq, session.turns
        ));
    }

    let mut out = vec![
        format!("# {}", session.sid),
        format!(
            "harness: {}  ·  cwd: {}  ·  turns: {}",
            session.harness,
            session.cwd.as_deref().unwrap_or("?"),
            session.turns
        ),
        format!("title: {}", session.title.as_deref().unwrap_or("?")),
        String::new(),
    ];
    let mut used: usize = out.iter().map(|line| line.chars().count() + 1).sum();
    let mut next_seq = None;
    for turn in turns {
        let mut block = vec![format!("[#{} {} {}]", turn.seq, turn.role, fmt_ms(turn.at))];
        if !turn.body.is_empty() {
            block.push(turn.body);
        }
        if !turn.thinking.is_empty() {
            block.push(format!("[thinking]\n{}", turn.thinking));
        }
        if !turn.tools.is_empty() {
            block.push(format!("[tools]\n{}", turn.tools));
        }
        let chunk = block.join("\n");
        let chunk_len = chunk.chars().count();
        if used + chunk_len > max_chars {
            next_seq = Some(turn.seq);
            break;
        }
        out.push(chunk);
        out.push(String::new());
        used += chunk_len + 1;
    }
    if let Some(seq) = next_seq {
        out.push(format!("… output capped. Continue with from_seq={seq}."));
    }
    Ok(out.join("\n").trim_end().to_string())
}

pub fn list_sessions(
    db: &Database,
    query: Option<&str>,
    harness: Option<&str>,
    cwd: Option<&str>,
    since: Option<&str>,
    limit: usize,
    include_trivial: bool,
) -> Result<String> {
    let mut where_parts = vec!["deleted=0".to_string()];
    let mut params: Vec<Value> = Vec::new();
    if !include_trivial {
        where_parts
            .push("COALESCE(title,'') NOT LIKE 'Generate a short git branch name%'".to_string());
    }
    if let Some(harness) = harness {
        where_parts.push("harness=?".to_string());
        params.push(Value::Text(harness.to_string()));
    }
    if let Some(cwd) = cwd {
        let base = cwd.trim_end_matches(['/', '\\']);
        where_parts.push("(cwd=? OR cwd LIKE ? OR cwd LIKE ?)".to_string());
        params.push(Value::Text(base.to_string()));
        params.push(Value::Text(format!("{base}/%")));
        params.push(Value::Text(format!("{base}\\%")));
    }
    if let Some(since_ms) = parse_since(since) {
        where_parts.push("COALESCE(ended_at,started_at)>=?".to_string());
        params.push(Value::Integer(since_ms));
    }
    if let Some(query) = query {
        where_parts.push("(sid LIKE ? OR title LIKE ? OR cwd LIKE ?)".to_string());
        let pattern = format!("%{query}%");
        params.push(Value::Text(pattern.clone()));
        params.push(Value::Text(pattern.clone()));
        params.push(Value::Text(pattern));
    }
    params.push(Value::Integer(limit.clamp(1, 100) as i64));
    let sql = format!(
        "SELECT sid,harness,cwd,title,turns,started_at,ended_at FROM sessions
         WHERE {} ORDER BY COALESCE(ended_at,started_at) DESC LIMIT ?",
        where_parts.join(" AND ")
    );
    let mut stmt = db.conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, Option<i64>>(5)?,
            row.get::<_, Option<i64>>(6)?,
        ))
    })?;
    let mut lines = Vec::new();
    for row in rows {
        let (sid, _harness, cwd, title, turns, started, ended) = row?;
        lines.push(format!(
            "{}  {}  {:>4} turns  {}",
            sid,
            fmt_ms(ended.or(started)),
            turns,
            cwd.as_deref().unwrap_or("?")
        ));
        if let Some(title) = title {
            lines.push(format!("   {}", truncate(&title, 160)));
        }
    }
    if lines.is_empty() {
        Ok("No sessions.".to_string())
    } else {
        Ok(lines.join("\n"))
    }
}

fn value_at(row: &rusqlite::Row<'_>, index: usize) -> String {
    match row.get_ref(index) {
        Ok(rusqlite::types::ValueRef::Null) => "NULL".to_string(),
        Ok(rusqlite::types::ValueRef::Integer(v)) => v.to_string(),
        Ok(rusqlite::types::ValueRef::Real(v)) => v.to_string(),
        Ok(rusqlite::types::ValueRef::Text(v)) => String::from_utf8_lossy(v).to_string(),
        Ok(rusqlite::types::ValueRef::Blob(v)) => format!("<{} bytes>", v.len()),
        Err(_) => "?".to_string(),
    }
}

pub fn run_sql(home: &Path, query: &str, max_rows: usize, timeout: Duration) -> Result<String> {
    let trimmed = query.trim().trim_end_matches(';').trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("select") || lower.starts_with("with")) {
        return Err(anyhow!("only SELECT / WITH queries are allowed"));
    }
    let db = Database::open_read(home)?;
    let start = Instant::now();
    db.conn
        .progress_handler(10_000, Some(move || start.elapsed() > timeout));
    let wrapped = format!("SELECT * FROM ({trimmed}) LIMIT {}", max_rows + 1);
    let mut stmt = db.conn.prepare(&wrapped)?;
    let columns: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = stmt.query([])?;
    let mut output = vec![
        columns.join(" | "),
        "-".repeat(columns.join(" | ").len().min(120)),
    ];
    let mut count = 0usize;
    let mut truncated = false;
    while let Some(row) = rows.next()? {
        if count >= max_rows {
            truncated = true;
            break;
        }
        let values: Vec<String> = (0..columns.len())
            .map(|index| truncate(&value_at(row, index), 200))
            .collect();
        output.push(values.join(" | "));
        count += 1;
    }
    if count == 0 {
        return Ok("0 rows".to_string());
    }
    if truncated {
        output.push(format!("… capped at {max_rows} rows"));
    }
    Ok(truncate(&output.join("\n"), 20_000))
}

pub fn stats(home: &Path, db: &Database) -> Result<String> {
    let mut lines = vec![
        format!("home: {}", home.display()),
        format!("db: {}", crate::util::db_path(home).display()),
    ];
    if let Ok(meta) = std::fs::metadata(crate::util::db_path(home)) {
        lines.push(format!("size: {:.1} MB", meta.len() as f64 / 1e6));
    }
    let mut stmt = db.conn.prepare(
        "SELECT harness,COUNT(*),SUM(turns),MIN(started_at),MAX(ended_at)
         FROM sessions WHERE deleted=0 GROUP BY harness ORDER BY COUNT(*) DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, Option<i64>>(2)?,
            row.get::<_, Option<i64>>(3)?,
            row.get::<_, Option<i64>>(4)?,
        ))
    })?;
    for row in rows {
        let (harness, sessions, turns, start, end) = row?;
        lines.push(format!(
            "{:<9} {:>5} sessions  {:>8} turns  {} → {}",
            harness,
            sessions,
            turns.unwrap_or(0),
            fmt_ms(start),
            fmt_ms(end)
        ));
    }
    let total: i64 = db
        .conn
        .query_row("SELECT COUNT(*) FROM turns", [], |row| row.get(0))?;
    lines.push(format!("total: {total} turns"));
    Ok(lines.join("\n"))
}

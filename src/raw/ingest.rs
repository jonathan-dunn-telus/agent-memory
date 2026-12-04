use super::{
    clip, ensure_layout, init_index, open_index, reset, safe_name, session_date, sessions_dir,
    turn_content,
};
use crate::adapters::Adapter;
use crate::config::Config;
use crate::discover::discover;
use crate::util::{ensure_home, now_s, IngestLock};
use anyhow::Result;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

const MAX_FILE_MB: u64 = 256;

#[derive(Debug, Default, Clone, Serialize)]
pub struct IngestSummary {
    pub files: usize,
    pub changed: usize,
    pub sessions: usize,
    pub turns: usize,
    pub seconds: f64,
    pub errors: usize,
    pub skipped_lock: bool,
}

fn mtime_ns(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

fn open_session_db(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "OFF")?;
    conn.pragma_update(None, "synchronous", "OFF")?;
    Ok(conn)
}

fn write_session_db(
    home: &Path,
    session_id: &str,
    session_index: i64,
    date: &str,
    turns: &[(i64, String, String)],
) -> Result<String> {
    let dir = sessions_dir(home);
    fs::create_dir_all(&dir)?;
    let file = format!("{:04}_{}.sqlite", session_index, safe_name(session_id));
    let path = dir.join(&file);
    let mut conn = open_session_db(&path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS session_meta(
           session_id TEXT PRIMARY KEY,
           session_index INTEGER NOT NULL,
           date TEXT NOT NULL,
           turn_count INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS turns(
           seq INTEGER PRIMARY KEY,
           role TEXT NOT NULL,
           content TEXT NOT NULL
         );",
    )?;
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM turns", [])?;
    tx.execute("DELETE FROM session_meta", [])?;
    tx.execute(
        "INSERT INTO session_meta(session_id,session_index,date,turn_count) VALUES(?1,?2,?3,?4)",
        params![session_id, session_index, date, turns.len() as i64],
    )?;
    {
        let mut stmt = tx.prepare("INSERT INTO turns(seq,role,content) VALUES(?1,?2,?3)")?;
        for (seq, role, content) in turns {
            stmt.execute(params![seq, role, content])?;
        }
    }
    tx.commit()?;
    crate::util::chmod_private(&path, 0o600);
    Ok(file)
}

fn next_session_index(
    conn: &Connection,
    cache: &mut HashMap<String, i64>,
    next: &mut i64,
    session_id: &str,
) -> Result<i64> {
    if let Some(index) = cache.get(session_id) {
        return Ok(*index);
    }
    if let Some(index) = conn
        .query_row(
            "SELECT session_index FROM sessions WHERE session_id=?1",
            [session_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    {
        cache.insert(session_id.to_string(), index);
        *next = (*next).max(index + 1);
        return Ok(index);
    }
    let index = *next;
    *next += 1;
    cache.insert(session_id.to_string(), index);
    Ok(index)
}

pub fn sync_index(home: &Path) -> Result<(usize, usize)> {
    ensure_layout(home)?;
    let mut index = open_index(home, true)?;
    init_index(&index, false)?;
    let dir = sessions_dir(home);
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|s| s.to_str()) == Some("sqlite"))
        .collect();
    files.sort();

    let tx = index.transaction()?;
    let mut synced_sessions = 0usize;
    let mut synced_turns = 0usize;
    for path in files {
        let sdb = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let meta = sdb
            .query_row(
                "SELECT session_id, session_index, date, turn_count FROM session_meta LIMIT 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((session_id, session_index, date, turn_count)) = meta else {
            continue;
        };
        let preview: String = sdb
            .query_row(
                "SELECT role, content FROM turns ORDER BY seq LIMIT 1",
                [],
                |row| {
                    let role: String = row.get(0)?;
                    let content: String = row.get(1)?;
                    Ok(format!("{role}: {content}"))
                },
            )
            .optional()?
            .unwrap_or_default();
        let preview = clip(&preview, 160).0;
        let db_file = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        tx.execute(
            "INSERT INTO sessions(session_id,session_index,date,turn_count,preview,db_file)
             VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(session_id) DO UPDATE SET
               session_index=excluded.session_index,
               date=excluded.date,
               turn_count=excluded.turn_count,
               preview=excluded.preview,
               db_file=excluded.db_file",
            params![
                session_id,
                session_index,
                date,
                turn_count,
                preview,
                db_file
            ],
        )?;

        let watermark: Option<i64> = tx
            .query_row(
                "SELECT indexed_seq FROM watermarks WHERE session_id=?1",
                [&session_id],
                |row| row.get(0),
            )
            .optional()?;
        let reset_session = watermark.is_some_and(|wm| turn_count <= wm);
        if reset_session {
            tx.execute(
                "INSERT INTO turns_fts(turns_fts,rowid,content)
                 SELECT 'delete', id, content FROM turns WHERE session_id=?1",
                [&session_id],
            )?;
            tx.execute("DELETE FROM turns WHERE session_id=?1", [&session_id])?;
            tx.execute("DELETE FROM watermarks WHERE session_id=?1", [&session_id])?;
        }
        let last_seq = if reset_session {
            -1
        } else {
            watermark.unwrap_or(-1)
        };
        let mut new_turns = sdb
            .prepare("SELECT seq, role, content FROM turns WHERE seq > ?1 ORDER BY seq")?
            .query_map([last_seq], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if new_turns.is_empty() && watermark.is_some() {
            continue;
        }
        let mut max_seq = last_seq;
        for (seq, role, content) in new_turns.drain(..) {
            tx.execute(
                "INSERT OR IGNORE INTO turns(session_id,session_index,date,seq,role,content)
                 VALUES(?1,?2,?3,?4,?5,?6)",
                params![session_id, session_index, date, seq, role, content],
            )?;
            let id: i64 = tx.query_row(
                "SELECT id FROM turns WHERE session_id=?1 AND seq=?2",
                params![session_id, seq],
                |row| row.get(0),
            )?;
            let inserted = tx.execute(
                "INSERT INTO turns_fts(rowid,content) VALUES(?1,?2)",
                params![id, content],
            );
            if inserted.is_ok() {
                synced_turns += 1;
            }
            max_seq = max_seq.max(seq);
        }
        tx.execute(
            "INSERT INTO watermarks(session_id,indexed_seq) VALUES(?1,?2)
             ON CONFLICT(session_id) DO UPDATE SET indexed_seq=excluded.indexed_seq",
            params![session_id, max_seq],
        )?;
        synced_sessions += 1;
    }
    tx.commit()?;
    Ok((synced_sessions, synced_turns))
}

pub fn ingest(home: &Path, full: bool, quiet: bool, only: &[String]) -> Result<IngestSummary> {
    let started = Instant::now();
    ensure_home(home)?;
    let lock = IngestLock::new(home);
    if !lock.acquire() {
        return Ok(IngestSummary {
            skipped_lock: true,
            ..Default::default()
        });
    }
    if full {
        reset(home)?;
    }
    ensure_layout(home)?;
    let config = Config::load(home)?;
    let index = open_index(home, true)?;
    init_index(&index, false)?;
    let sources = discover(&config);
    let only: Vec<Adapter> = only
        .iter()
        .filter_map(|name| name.parse::<Adapter>().ok())
        .collect();
    let sources: Vec<_> = sources
        .into_iter()
        .filter(|source| only.is_empty() || only.contains(&source.adapter))
        .collect();
    let mut summary = IngestSummary::default();
    let mut index_cache: HashMap<String, i64> = HashMap::new();
    let mut next_index: i64 = index
        .query_row(
            "SELECT COALESCE(MAX(session_index),0)+1 FROM sessions",
            [],
            |row| row.get(0),
        )
        .unwrap_or(1);

    for (position, source) in sources.iter().enumerate() {
        summary.files += 1;
        let Ok(meta) = fs::metadata(&source.path) else {
            continue;
        };
        if meta.len() > MAX_FILE_MB * 1024 * 1024 {
            eprintln!(
                "warning: skipping {} ({} MB > {} MB)",
                source.path.display(),
                meta.len() / 1_000_000,
                MAX_FILE_MB
            );
            continue;
        }
        let path_string = source.path.to_string_lossy().to_string();
        let mtime = mtime_ns(&meta);
        let size = meta.len() as i64;
        if !full {
            if let Some((old_mtime, old_size)) = index
                .query_row(
                    "SELECT mtime_ns,size FROM files WHERE path=?1",
                    [&path_string],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
                )
                .optional()?
            {
                if old_mtime == mtime && old_size == size {
                    continue;
                }
            }
        }
        let parsed = match source.adapter.parse(&source.path, &config) {
            Ok(parsed) => parsed,
            Err(error) => {
                summary.errors += 1;
                if summary.errors <= 5 {
                    eprintln!("warning: {}: {error}", source.path.display());
                }
                continue;
            }
        };
        let mut file_sessions = 0i64;
        let mut file_turns = 0i64;
        for session in parsed {
            let date = session_date(&session.meta);
            let native = session
                .meta
                .native_id
                .clone()
                .unwrap_or_else(|| source.path.display().to_string());
            let session_id = format!("{}:{}", source.adapter.as_str(), native);
            let session_index =
                next_session_index(&index, &mut index_cache, &mut next_index, &session_id)?;
            let mut turns = Vec::new();
            for turn in &session.turns {
                let content = turn_content(turn);
                if content.is_empty() {
                    continue;
                }
                let seq = turns.len() as i64;
                turns.push((seq, turn.role.clone(), content));
            }
            if turns.is_empty() {
                continue;
            }
            write_session_db(home, &session_id, session_index, &date, &turns)?;
            summary.sessions += 1;
            summary.turns += turns.len();
            file_sessions += 1;
            file_turns += turns.len() as i64;
        }
        index.execute(
            "INSERT OR REPLACE INTO files(path,adapter,mtime_ns,size,sessions,turns,ingested_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                path_string,
                source.adapter.as_str(),
                mtime,
                size,
                file_sessions,
                file_turns,
                now_s()
            ],
        )?;
        summary.changed += 1;
        if !quiet && (position + 1) % 250 == 0 {
            eprintln!(
                "  {}/{} files, {} sessions, {} turns…",
                position + 1,
                sources.len(),
                summary.sessions,
                summary.turns
            );
        }
    }
    drop(index);
    let (synced_sessions, synced_turns) = sync_index(home)?;
    let elapsed = started.elapsed().as_secs_f64();
    summary.seconds = elapsed;
    if !quiet {
        eprintln!(
            "raw ingest: {} files ({} changed), {} sessions, {} turns, synced {} sessions / {} turns, {:.1}s",
            summary.files,
            summary.changed,
            summary.sessions,
            summary.turns,
            synced_sessions,
            synced_turns,
            elapsed
        );
        if summary.errors > 0 {
            eprintln!("warnings: {} files could not be parsed", summary.errors);
        }
    }
    Ok(summary)
}

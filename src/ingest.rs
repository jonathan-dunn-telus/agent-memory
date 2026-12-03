use crate::adapters::{Adapter, ParsedSession};
use crate::config::Config;
use crate::db::{secure, Database};
use crate::discover::discover;
use crate::redact::redact_text;
use crate::util::{clean_text, db_path, ensure_home, now_s, one_line_title, truncate, IngestLock};
use anyhow::Result;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_FILE_MB: u64 = 256;

#[derive(Debug, Default, Clone)]
pub struct IngestSummary {
    pub files: usize,
    pub changed: usize,
    pub turns: usize,
    pub sessions: usize,
    pub redactions: usize,
    pub seconds: f64,
    pub errors: usize,
    pub skipped_lock: bool,
}

impl IngestSummary {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "files": self.files,
            "changed": self.changed,
            "turns": self.turns,
            "sessions": self.sessions,
            "redactions": self.redactions,
            "seconds": self.seconds,
            "errors": self.errors,
            "skipped_lock": self.skipped_lock,
        })
    }
}

fn mtime_ns(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

fn prepare_turn(turn: &mut crate::adapters::Turn, config: &Config, redactions: &mut usize) {
    turn.body = truncate(&clean_text(&turn.body), config.max_body_chars);
    turn.thinking = truncate(&clean_text(&turn.thinking), config.max_thinking_chars);
    turn.tools = truncate(&clean_text(&turn.tools), config.max_tool_chars);
    if config.redact {
        let (body, a) = redact_text(&turn.body);
        let (thinking, b) = redact_text(&turn.thinking);
        let (tools, c) = redact_text(&turn.tools);
        turn.body = body;
        turn.thinking = thinking;
        turn.tools = tools;
        *redactions += a + b + c;
    }
}

fn prepare_session(
    mut session: ParsedSession,
    config: &Config,
    redactions: &mut usize,
) -> ParsedSession {
    if config.redact {
        if let Some(title) = session.meta.title.take() {
            let (redacted, count) = redact_text(&title);
            *redactions += count;
            let title = one_line_title(&redacted);
            session.meta.title = if title.is_empty() { None } else { Some(title) };
        }
    }
    for turn in &mut session.turns {
        prepare_turn(turn, config, redactions);
    }
    session.turns.retain(|turn| {
        !(turn.body.is_empty() && turn.thinking.is_empty() && turn.tools.is_empty())
    });
    session
}

pub fn ingest(home: &Path, full: bool, quiet: bool, only: &[String]) -> Result<IngestSummary> {
    let started = SystemTime::now();
    ensure_home(home)?;
    let config = Config::load(home)?;
    let lock = IngestLock::new(home);
    if !lock.acquire() {
        return Ok(IngestSummary {
            skipped_lock: true,
            ..Default::default()
        });
    }

    let mut db = Database::open(home)?;
    db.init(full)?;
    let sources = discover(&config);
    let only: Vec<Adapter> = only
        .iter()
        .filter_map(|name| name.parse::<Adapter>().ok())
        .collect();
    let sources: Vec<_> = sources
        .into_iter()
        .filter(|source| only.is_empty() || only.contains(&source.adapter))
        .collect();
    let total_files = sources.len();
    let mut summary = IngestSummary::default();

    for (index, source) in sources.iter().enumerate() {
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
            if let Ok(Some((old_mtime, old_size))) = db.file_state(&path_string) {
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
            let session = prepare_session(session, &config, &mut summary.redactions);
            if session.turns.is_empty() {
                continue;
            }
            let native = session
                .meta
                .native_id
                .clone()
                .unwrap_or_else(|| source.path.display().to_string());
            let key = if source.adapter == Adapter::OpenCode {
                format!("opencode:{native}")
            } else {
                format!("{}:{}", source.adapter.as_str(), path_string)
            };
            let existed = db.file_state(&path_string).ok().flatten().is_some();
            db.upsert_session(&key, &path_string, source.adapter.as_str(), &session.meta)?;
            let inserted = db.insert_turns(&key, &session.turns)?;
            summary.turns += inserted;
            summary.sessions += usize::from(!existed);
            file_sessions += 1;
            file_turns += inserted as i64;
        }
        db.record_file(
            &path_string,
            source.adapter.as_str(),
            mtime,
            size,
            file_sessions,
            file_turns,
        )?;
        summary.changed += 1;
        if !quiet && (index + 1) % 250 == 0 {
            eprintln!(
                "  {}/{} files, {} turns…",
                index + 1,
                total_files,
                summary.turns
            );
        }
    }

    if full {
        db.rebuild_fts()?;
    }
    db.set_meta("last_ingest", &now_s().to_string())?;
    secure(home);
    summary.seconds = started.elapsed().map(|d| d.as_secs_f64()).unwrap_or(0.0);
    if !quiet {
        eprintln!(
            "ingested {}/{} files ({} changed): +{} turns, +{} sessions, {} redactions, {:.1}s",
            summary.files,
            total_files,
            summary.changed,
            summary.turns,
            summary.sessions,
            summary.redactions,
            summary.seconds
        );
        if summary.errors > 0 {
            eprintln!("warnings: {} files could not be parsed", summary.errors);
        }
    }
    Ok(summary)
}

pub fn maybe_refresh(home: &Path, config: &Config, quiet: bool) {
    if !db_path(home).exists() {
        return;
    }
    if config.refresh_seconds == 0 {
        return;
    }
    let Ok(db) = Database::open_read(home) else {
        return;
    };
    let last = db
        .meta("last_ingest")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    if now_s() - last < config.refresh_seconds as i64 {
        return;
    }
    drop(db);
    if let Err(error) = ingest(home, false, quiet, &[]) {
        eprintln!("warning: refresh failed: {error}");
    }
}

use crate::config::Config;
use crate::db::Database;
use crate::discover::discover;
use crate::export::export;
use crate::ingest::{ingest, ingest_with_progress, maybe_refresh, summary_line};
use crate::install;
use crate::mcp;
use crate::render;
use crate::search::{
    list_sessions, read_session, run_sql, search, stats, SearchHit, SearchOptions,
};
use crate::ui::{with_spinner, Reporter, Style};
use crate::util::{db_path, default_home};
use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const EXAMPLES: &str = "\
Examples:
  agent-memory doctor
  agent-memory ingest
  agent-memory search \"typesafe gateway\" --since 30d
  agent-memory read omp:01a23c49 --from 400 --to 420
  agent-memory sessions --harness omp
  agent-memory sql \"select harness,count(*) from sessions group by harness\"
  agent-memory mcp
  agent-memory install --dry-run
  agent-memory --raw ingest --full
  agent-memory --raw search 'kong AND auth'
  agent-memory --raw read claude:b96d252a --from 0 --to 20
";

#[derive(Debug, Parser)]
#[command(
    name = "agent-memory",
    version,
    about = "Local, lossless session memory for coding agents",
    long_about = "One binary. SQLite FTS5 over Claude Code, omp, Codex, OpenCode and Gemini CLI \
session transcripts. Safe by default; --raw provides the benchmark-parity \
per-session/global-index model with raw FTS5 syntax.",
    after_help = EXAMPLES
)]
pub struct Cli {
    /// Data directory (default: ~/.agent-memory or AGENT_MEMORY_HOME)
    #[arg(long, global = true, env = "AGENT_MEMORY_HOME", value_name = "DIR")]
    pub home: Option<PathBuf>,

    /// Use the raw benchmark index (per-session SQLite + porter FTS5)
    #[arg(long, global = true)]
    pub raw: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show detected sources, database and registration state
    Doctor,
    /// Incrementally import session transcripts
    Ingest {
        /// Drop and rebuild the index
        #[arg(long)]
        full: bool,
        #[arg(long)]
        quiet: bool,
        /// Comma-separated adapters: claude,omp,codex,opencode,gemini,pi,antigravity
        #[arg(long)]
        only: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Search all past sessions
    Search {
        query: String,
        #[arg(long)]
        harness: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
        /// 7d, 24h, 2w or YYYY-MM-DD
        #[arg(long)]
        since: Option<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        no_refresh: bool,
        /// Raw mode: filter from YYYY-MM-DD
        #[arg(long)]
        from_date: Option<String>,
        /// Raw mode: filter through YYYY-MM-DD
        #[arg(long)]
        to_date: Option<String>,
        /// Raw mode: user or assistant
        #[arg(long)]
        role: Option<String>,
        /// Raw mode: restrict to a session id (repeatable)
        #[arg(long = "session")]
        session_ids: Vec<String>,
    },
    /// Read a verbatim session window
    Read {
        session: String,
        #[arg(long = "from", default_value_t = 0)]
        from_seq: i64,
        #[arg(long = "to", default_value_t = 0)]
        to_seq: i64,
        #[arg(long, default_value_t = 24_000)]
        max_chars: usize,
        /// Raw mode: maximum turns to return
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        json: bool,
    },
    /// List recent sessions
    Sessions {
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        harness: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long)]
        since: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Include helper sessions such as branch-name generation
        #[arg(long = "all")]
        include_trivial: bool,
        #[arg(long)]
        no_refresh: bool,
        /// Raw mode: filter from YYYY-MM-DD
        #[arg(long)]
        from_date: Option<String>,
        /// Raw mode: filter through YYYY-MM-DD
        #[arg(long)]
        to_date: Option<String>,
        /// Raw mode: pagination offset
        #[arg(long)]
        cursor: Option<i64>,
        #[arg(long)]
        json: bool,
    },
    /// Run a read-only SELECT over the database
    Sql { query: String },
    /// Show counts and date ranges
    Stats,
    /// Write per-session Markdown digests for qmd
    Export {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Run the MCP stdio server
    Mcp,
    /// Detect harnesses and register the MCP server
    Install {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        no_ingest: bool,
        /// Print full registration commands and paths
        #[arg(long)]
        verbose: bool,
        /// Minimal output for the one-line installer
        #[arg(long)]
        quiet: bool,
    },
}

fn normalize_home(home: Option<PathBuf>) -> Result<PathBuf> {
    let path = home.unwrap_or_else(default_home);
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn require_db(home: &std::path::Path) -> Result<()> {
    if !db_path(home).exists() {
        return Err(anyhow!(
            "no index yet; run `agent-memory --home {} ingest`",
            home.display()
        ));
    }
    Ok(())
}

pub fn run(cli: Cli) -> Result<()> {
    let home = normalize_home(cli.home)?;
    if cli.raw {
        return run_raw(&home, cli.command);
    }
    match cli.command {
        Command::Doctor => doctor(&home),
        Command::Ingest {
            full,
            quiet,
            only,
            json,
        } => {
            let only: Vec<String> = only
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            let summary = if quiet || json {
                ingest(&home, full, quiet, &only)?
            } else {
                let mut reporter = Reporter::new();
                let summary = ingest_with_progress(
                    &home,
                    full,
                    true,
                    &only,
                    Some(&mut |progress| {
                        reporter.update(
                            progress.done,
                            progress.total,
                            progress.turns,
                            progress.redactions,
                        )
                    }),
                )?;
                reporter.finish(&summary_line(&summary));
                summary
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&summary.to_json())?);
            }
            Ok(())
        }
        Command::Search {
            query,
            harness,
            cwd,
            since,
            limit,
            json,
            no_refresh,
            ..
        } => {
            require_db(&home)?;
            let config = Config::load(&home)?;
            if json {
                if !no_refresh {
                    maybe_refresh(&home, &config, true);
                }
                let db = Database::open_read(&home)?;
                let hits = search(
                    &db,
                    &SearchOptions {
                        query: &query,
                        harness: harness.as_deref(),
                        cwd: cwd.as_deref(),
                        since: since.as_deref(),
                        limit,
                    },
                )?;
                println!("{}", serde_json::to_string_pretty(&hits)?);
                return Ok(());
            }
            let style = Style::detect();
            let (hits, elapsed) = with_spinner(
                "Searching sessions",
                || -> Result<(Vec<SearchHit>, std::time::Duration)> {
                    if !no_refresh {
                        maybe_refresh(&home, &config, true);
                    }
                    let db = Database::open_read(&home)?;
                    let started = std::time::Instant::now();
                    let hits = search(
                        &db,
                        &SearchOptions {
                            query: &query,
                            harness: harness.as_deref(),
                            cwd: cwd.as_deref(),
                            since: since.as_deref(),
                            limit,
                        },
                    )?;
                    Ok((hits, started.elapsed()))
                },
            )?;
            println!(
                "{}",
                render::search(&hits, &query, harness.as_deref(), elapsed, &style)
            );
            Ok(())
        }
        Command::Read {
            session,
            from_seq,
            to_seq,
            max_chars,
            ..
        } => {
            require_db(&home)?;
            let db = Database::open_read(&home)?;
            println!(
                "{}",
                read_session(&db, &session, from_seq, to_seq, max_chars)?
            );
            Ok(())
        }
        Command::Sessions {
            query,
            harness,
            cwd,
            since,
            limit,
            include_trivial,
            no_refresh,
            ..
        } => {
            require_db(&home)?;
            let config = Config::load(&home)?;
            if !no_refresh {
                maybe_refresh(&home, &config, true);
            }
            let db = Database::open_read(&home)?;
            println!(
                "{}",
                list_sessions(
                    &db,
                    query.as_deref(),
                    harness.as_deref(),
                    cwd.as_deref(),
                    since.as_deref(),
                    limit,
                    include_trivial
                )?
            );
            Ok(())
        }
        Command::Sql { query } => {
            require_db(&home)?;
            println!("{}", run_sql(&home, &query, 200, Duration::from_secs(5))?);
            Ok(())
        }
        Command::Stats => {
            require_db(&home)?;
            let db = Database::open_read(&home)?;
            println!("{}", stats(&home, &db)?);
            Ok(())
        }
        Command::Export { out } => export(&home, out.as_deref()),
        Command::Mcp => mcp::serve(&home),
        Command::Install {
            dry_run,
            no_ingest,
            verbose,
            quiet,
        } => install::install(&home, dry_run, no_ingest, verbose, quiet),
    }
}

fn raw_only_error(flag: &str) -> Result<()> {
    Err(anyhow!(
        "{flag} is a safe-mode filter; raw mode uses --from-date/--to-date/--session/--role"
    ))
}

fn run_raw(home: &Path, command: Command) -> Result<()> {
    let policy = crate::raw::Policy::default();
    match command {
        Command::Ingest {
            full,
            quiet,
            only,
            json,
        } => {
            let only: Vec<String> = only
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if !quiet {
                eprintln!(
                    "warning: raw mode stores verbatim turns, including secrets; use safe mode for daily use"
                );
            }
            let summary = crate::raw::ingest(home, full, quiet, &only)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            }
            Ok(())
        }
        Command::Search {
            query,
            harness,
            cwd,
            since,
            limit,
            json,
            from_date,
            to_date,
            role,
            session_ids,
            ..
        } => {
            if harness.is_some() {
                return raw_only_error("--harness");
            }
            if cwd.is_some() {
                return raw_only_error("--cwd");
            }
            if since.is_some() {
                return raw_only_error("--since");
            }
            let result = crate::raw::search(
                home,
                &crate::raw::SearchOptions {
                    query: &query,
                    session_ids: &session_ids,
                    from_date: from_date.as_deref(),
                    to_date: to_date.as_deref(),
                    role: role.as_deref(),
                    limit: Some(limit),
                },
                &policy,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!(
                    "  raw search  ·  \"{query}\"  ·  {} hits{}",
                    result.hits.len(),
                    if result.more { " (more)" } else { "" }
                );
                for hit in &result.hits {
                    println!(
                        "\n  {}  ·  {}  ·  #{} {}  ·  {:.2}",
                        hit.session_id, hit.date, hit.seq, hit.role, hit.score
                    );
                    println!("    {}", hit.snippet.replace('\n', " "));
                    println!(
                        "    read: agent-memory --raw read {} --from {} --to {}",
                        hit.session_id,
                        hit.seq.saturating_sub(2).max(0),
                        hit.seq + 12
                    );
                }
            }
            Ok(())
        }
        Command::Read {
            session,
            from_seq,
            to_seq,
            json,
            limit,
            ..
        } => {
            let result = crate::raw::read(
                home,
                &session,
                Some(from_seq),
                if to_seq <= 0 { None } else { Some(to_seq) },
                limit,
                &policy,
            )?;
            if json {
                let mut value = serde_json::to_value(&result)?;
                if let Some(object) = value.as_object_mut() {
                    object.insert("policy".to_string(), serde_json::to_value(&policy)?);
                }
                println!("{}", serde_json::to_string_pretty(&value)?);
            } else {
                println!(
                    "# {}  ·  {}  ·  {} turns",
                    result.session_id, result.date, result.turn_count
                );
                for turn in &result.turns {
                    println!("\n[#{} {}]", turn.seq, turn.role);
                    println!("{}", turn.content);
                    if turn.truncated {
                        println!("… truncated");
                    }
                }
                if result.more {
                    println!("\n… more turns available; use --from/--to or --limit");
                }
            }
            Ok(())
        }
        Command::Sessions {
            query,
            harness,
            cwd,
            since,
            limit,
            from_date,
            to_date,
            cursor,
            json,
            ..
        } => {
            if query.is_some() || harness.is_some() || cwd.is_some() || since.is_some() {
                return raw_only_error("--query/--harness/--cwd/--since");
            }
            let result = crate::raw::list(
                home,
                from_date.as_deref(),
                to_date.as_deref(),
                cursor,
                Some(limit),
                &policy,
            )?;
            if json {
                let mut value = serde_json::to_value(&result)?;
                if let Some(object) = value.as_object_mut() {
                    object.insert("policy".to_string(), serde_json::to_value(&policy)?);
                }
                println!("{}", serde_json::to_string_pretty(&value)?);
            } else {
                println!(
                    "  raw sessions  ·  {} total{}",
                    result.total_sessions,
                    result
                        .next_cursor
                        .map(|c| format!("  ·  next cursor {c}"))
                        .unwrap_or_default()
                );
                for session in &result.sessions {
                    println!(
                        "\n  {:>4}  {}  {:>5} turns  {}",
                        session.session_index, session.date, session.turn_count, session.session_id
                    );
                    println!("        {}", session.preview);
                }
            }
            Ok(())
        }
        Command::Sql { query } => {
            let result = crate::raw::sql(home, &query, &policy)?;
            println!("{}", result.text);
            Ok(())
        }
        Command::Stats => {
            println!("{}", crate::raw::stats(home)?);
            Ok(())
        }
        Command::Doctor => {
            println!("{}", crate::raw::stats(home)?);
            Ok(())
        }
        Command::Mcp => crate::raw::serve_mcp(home),
        Command::Export { .. } => Err(anyhow!("--raw does not support export; use safe mode")),
        Command::Install { .. } => Err(anyhow!("--raw does not support install; use safe mode")),
    }
}

fn doctor(home: &std::path::Path) -> Result<()> {
    println!("agent-memory {}", env!("CARGO_PKG_VERSION"));
    println!("sqlite: {}", rusqlite::version());
    println!("fts5: {}", fts5_available());
    println!("home: {}", home.display());
    println!(
        "db: {}{}",
        db_path(home).display(),
        if db_path(home).exists() {
            ""
        } else {
            " (not created)"
        }
    );
    let config = Config::load(home)?;
    println!("redaction: {}", if config.redact { "on" } else { "off" });
    println!();

    let sources = discover(&config);
    let mut by_adapter: HashMap<&str, Vec<&PathBuf>> = HashMap::new();
    for source in &sources {
        by_adapter
            .entry(source.adapter.as_str())
            .or_default()
            .push(&source.path);
    }
    for name in [
        "claude",
        "omp",
        "pi",
        "codex",
        "opencode",
        "gemini",
        "antigravity",
    ] {
        let files = by_adapter.get(name).cloned().unwrap_or_default();
        if files.is_empty() {
            println!("{name:<12} no files found");
            continue;
        }
        let root = files[0].parent().unwrap_or(files[0].as_path());
        println!("{name:<12} {:>4} files  {}", files.len(), root.display());
    }
    println!();
    let registrations = install::registered();
    println!(
        "registered: {}",
        registrations
            .iter()
            .map(|(name, ok)| format!("{name}={}", if *ok { "yes" } else { "no" }))
            .collect::<Vec<_>>()
            .join("  ")
    );
    if db_path(home).exists() {
        println!();
        let db = Database::open_read(home)?;
        println!("{}", stats(home, &db)?);
    }
    Ok(())
}

fn fts5_available() -> bool {
    Connection::open_in_memory()
        .and_then(|conn| conn.execute_batch("CREATE VIRTUAL TABLE t USING fts5(x)"))
        .is_ok()
}

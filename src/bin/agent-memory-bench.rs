use agent_memory::db::Database;
use agent_memory::raw::{self, Policy, SearchOptions as RawSearchOptions};
use agent_memory::search::{search as safe_search, SearchOptions as SafeSearchOptions};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SESSIONS: usize = 100;
const TURNS: usize = 40;

fn unique_dir() -> PathBuf {
    std::env::temp_dir().join(format!("agent-memory-bench-{}", std::process::id()))
}

fn write_fixture(root: &Path) {
    let claude = root.join("claude");
    fs::create_dir_all(claude.join("projects/bench")).unwrap();
    for session in 0..SESSIONS {
        let mut lines = Vec::new();
        for turn in 0..TURNS {
            let role = if turn % 2 == 0 { "user" } else { "assistant" };
            let needle = format!("needle{session:03}t{turn:02}");
            let content = format!(
                "Session {session} turn {turn}. Kong endpoint auth token discussion. Marker {needle}."
            );
            lines.push(
                json!({
                    "type": role,
                    "sessionId": format!("bench-{session:03}"),
                    "cwd": "/work/bench",
                    "timestamp": "2026-01-01T10:00:00Z",
                    "uuid": format!("{session}-{turn}"),
                    "message": {
                        "role": role,
                        "model": "bench-model",
                        "content": [{"type": "text", "text": content}]
                    }
                })
                .to_string(),
            );
        }
        fs::write(
            claude.join(format!("projects/bench/bench-{session:03}.jsonl")),
            lines.join("\n") + "\n",
        )
        .unwrap();
    }
    let config = json!({
        "sources": {"claude": true, "omp": false, "codex": false, "opencode": false, "gemini": false, "pi": false, "antigravity": false},
        "paths": {"claude": claude.to_string_lossy()},
        "redact": false,
        "refresh_seconds": 0
    });
    fs::write(root.join("config.json"), config.to_string()).unwrap();
}

fn size_of_dir(path: &Path) -> u64 {
    let mut total = 0;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                total += size_of_dir(&path);
            } else if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    total
}

fn percentile(sorted: &[Duration], p: usize) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    sorted[(p.min(100) * (sorted.len() - 1)) / 100]
}

fn main() {
    let root = unique_dir();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    write_fixture(&root);
    let home = root.clone();
    let policy = Policy::default();

    let start = Instant::now();
    let raw_summary = raw::ingest(&home, true, true, &[]).unwrap();
    let raw_ingest = start.elapsed();

    let start = Instant::now();
    let safe_summary = agent_memory::ingest::ingest(&home, true, true, &[]).unwrap();
    let safe_ingest = start.elapsed();

    let raw_size = size_of_dir(&home.join("raw"));
    let safe_size = fs::metadata(home.join("memory.sqlite"))
        .map(|m| m.len())
        .unwrap_or(0);

    let mut raw_times = Vec::new();
    let mut safe_times = Vec::new();
    let mut raw_hits = 0;
    let mut safe_hits = 0;
    let queries: Vec<String> = (0..30)
        .map(|n| format!("needle{:03}t{:02}", n * 3, 5))
        .collect();
    for query in &queries {
        let start = Instant::now();
        let result = raw::search(
            &home,
            &RawSearchOptions {
                query,
                session_ids: &[],
                from_date: None,
                to_date: None,
                role: None,
                limit: Some(25),
            },
            &policy,
        )
        .unwrap();
        raw_times.push(start.elapsed());
        if result
            .hits
            .iter()
            .any(|hit| hit.session_id == format!("claude:bench-{}", &query[6..9]))
        {
            raw_hits += 1;
        }

        let start = Instant::now();
        let db = Database::open_read(&home).unwrap();
        let result = safe_search(
            &db,
            &SafeSearchOptions {
                query,
                harness: None,
                cwd: None,
                since: None,
                limit: 25,
            },
        )
        .unwrap();
        safe_times.push(start.elapsed());
        if result
            .iter()
            .any(|hit| hit.sid == format!("claude:bench-{}", &query[6..9]))
        {
            safe_hits += 1;
        }
    }
    raw_times.sort();
    safe_times.sort();
    let raw_boolean = raw::search(
        &home,
        &RawSearchOptions {
            query: "needle042*",
            session_ids: &[],
            from_date: None,
            to_date: None,
            role: None,
            limit: Some(5),
        },
        &policy,
    )
    .unwrap();
    let safe_boolean = {
        let db = Database::open_read(&home).unwrap();
        safe_search(
            &db,
            &SafeSearchOptions {
                query: "needle042*",
                harness: None,
                cwd: None,
                since: None,
                limit: 5,
            },
        )
        .unwrap()
    };

    println!("# agent-memory benchmark\n");
    println!(
        "Synthetic corpus: **{} sessions × {} turns = {} turns** across {} JSONL files.\n",
        SESSIONS,
        TURNS,
        SESSIONS * TURNS,
        SESSIONS
    );
    println!("| Metric | raw mode | safe mode |");
    println!("|---|---:|---:|");
    println!("| Full ingest | {:?} | {:?} |", raw_ingest, safe_ingest);
    println!(
        "| Ingested turns | {} | {} |",
        raw_summary.turns, safe_summary.turns
    );
    println!(
        "| Index size | {:.1} MB | {:.1} MB |",
        raw_size as f64 / 1e6,
        safe_size as f64 / 1e6
    );
    println!(
        "| Search p50 | {:.2} ms | {:.2} ms |",
        percentile(&raw_times, 50).as_secs_f64() * 1000.0,
        percentile(&safe_times, 50).as_secs_f64() * 1000.0
    );
    println!(
        "| Search p95 | {:.2} ms | {:.2} ms |",
        percentile(&raw_times, 95).as_secs_f64() * 1000.0,
        percentile(&safe_times, 95).as_secs_f64() * 1000.0
    );
    println!(
        "| Recall@10 (30 planted terms) | {}/30 | {}/30 |",
        raw_hits, safe_hits
    );
    println!(
        "| Prefix query `needle042*` | {} hits | {} hits |",
        raw_boolean.hits.len(),
        safe_boolean.len()
    );
    println!("\nRaw mode uses per-session SQLite files, a synced global index, `porter unicode61` FTS5, and raw MATCH syntax. Safe mode uses the weighted `body`/`thinking`/`tools` index with redaction and ingest caps.");
    let _ = fs::remove_dir_all(&root);
}

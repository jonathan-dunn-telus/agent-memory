use crate::config::Config;
use crate::db::Database;
use crate::ingest::{ingest, maybe_refresh};
use crate::search::{format_hits, list_sessions, read_session, run_sql, search, SearchOptions};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::Duration;

const INSTRUCTIONS: &str = "This server searches the user's past coding sessions across \
Claude Code, omp, pi, Codex, OpenCode, Gemini CLI and Antigravity. Use it before asking the user to repeat \
prior context: when they say \"last time\", \"we fixed\", \"that repo\", \"remind me\", or \
reference an earlier decision, call search first. Search handles both natural language and \
exact identifiers (file paths, env vars, error strings). Follow a hit with read to get the \
verbatim turns. Use sessions to browse and sql for aggregates. All data is local; secrets \
are redacted at ingest.";

fn tools() -> Value {
    json!([
        {
            "name": "search",
            "description": "Search past sessions across all harnesses. Returns session ids, dates, cwds and ranked snippets. Follow with read.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "harness": {"type": "string", "description": "claude, omp, pi, codex, opencode, gemini, antigravity"},
                    "cwd": {"type": "string"},
                    "since": {"type": "string", "description": "7d, 24h, 2w or YYYY-MM-DD"},
                    "limit": {"type": "integer"}
                },
                "required": ["query"]
            }
        },
        {
            "name": "read",
            "description": "Read a verbatim window of turns from one past session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": {"type": "string"},
                    "from_seq": {"type": "integer"},
                    "to_seq": {"type": "integer"},
                    "max_chars": {"type": "integer"}
                },
                "required": ["session"]
            }
        },
        {
            "name": "sessions",
            "description": "List recent past sessions, optionally filtered by text, harness, cwd or date.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "harness": {"type": "string"},
                    "cwd": {"type": "string"},
                    "since": {"type": "string"},
                    "limit": {"type": "integer"},
                    "include_trivial": {"type": "boolean"}
                }
            }
        },
        {
            "name": "sql",
            "description": "Run a read-only SELECT over the local memory DB. Tables: sessions(key,sid,harness,native_id,path,cwd,title,model,started_at,ended_at,turns,deleted) and turns(id,session_key,seq,role,at,body,thinking,tools). Max 200 rows.",
            "inputSchema": {
                "type": "object",
                "properties": {"query": {"type": "string"}},
                "required": ["query"]
            }
        },
        {
            "name": "refresh",
            "description": "Run an incremental import of new session data now.",
            "inputSchema": {"type": "object", "properties": {}}
        }
    ])
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn arg_i64(args: &Value, key: &str) -> Option<i64> {
    args.get(key).and_then(Value::as_i64)
}

pub fn dispatch(home: &Path, name: &str, args: &Value) -> Result<String> {
    match name {
        "search" => {
            let config = Config::load(home)?;
            maybe_refresh(home, &config, true);
            let db = Database::open_read(home)?;
            let limit = arg_i64(args, "limit")
                .map(|v| v.clamp(1, 50) as usize)
                .unwrap_or(config.max_results);
            let options = SearchOptions {
                query: arg_str(args, "query").unwrap_or(""),
                harness: arg_str(args, "harness"),
                cwd: arg_str(args, "cwd"),
                since: arg_str(args, "since"),
                limit,
            };
            let hits = search(&db, &options)?;
            Ok(format_hits(&hits, limit, true))
        }
        "read" => {
            let db = Database::open_read(home)?;
            read_session(
                &db,
                arg_str(args, "session").unwrap_or(""),
                arg_i64(args, "from_seq").unwrap_or(1),
                arg_i64(args, "to_seq").unwrap_or(0),
                arg_i64(args, "max_chars")
                    .unwrap_or(24_000)
                    .clamp(1_000, 100_000) as usize,
            )
        }
        "sessions" => {
            let db = Database::open_read(home)?;
            list_sessions(
                &db,
                arg_str(args, "query"),
                arg_str(args, "harness"),
                arg_str(args, "cwd"),
                arg_str(args, "since"),
                arg_i64(args, "limit").unwrap_or(20).clamp(1, 100) as usize,
                args.get("include_trivial")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            )
        }
        "sql" => run_sql(
            home,
            arg_str(args, "query").unwrap_or(""),
            200,
            Duration::from_secs(5),
        ),
        "refresh" => {
            let summary = ingest(home, false, true, &[])?;
            Ok(serde_json::to_string(&summary.to_json())?)
        }
        other => Err(anyhow!("unknown tool: {other}")),
    }
}

fn write_message(out: &mut impl Write, value: &Value) -> Result<()> {
    writeln!(out, "{}", serde_json::to_string(value)?)?;
    out.flush()?;
    Ok(())
}

fn result(out: &mut impl Write, id: &Value, payload: Value) -> Result<()> {
    write_message(out, &json!({"jsonrpc": "2.0", "id": id, "result": payload}))
}

fn error(out: &mut impl Write, id: &Value, code: i64, message: &str) -> Result<()> {
    write_message(
        out,
        &json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    )
}

pub fn serve(home: &Path) -> Result<()> {
    let stdin = std::io::stdin();
    let mut input = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut line = String::new();

    loop {
        line.clear();
        let read = input.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(_) => {
                error(&mut out, &Value::Null, -32700, "parse error")?;
                continue;
            }
        };
        let Some(object) = request.as_object() else {
            error(&mut out, &Value::Null, -32600, "invalid request")?;
            continue;
        };
        let method = object.get("method").and_then(Value::as_str).unwrap_or("");
        let id = object.get("id").cloned().unwrap_or(Value::Null);
        let is_notification = !object.contains_key("id");
        if method == "exit" {
            break;
        }
        if method == "initialize" {
            let params = object.get("params").cloned().unwrap_or(Value::Null);
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("");
            let version = if ["2024-11-05", "2025-03-26", "2025-06-18"].contains(&requested) {
                requested
            } else {
                "2025-06-18"
            };
            result(
                &mut out,
                &id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "agent-memory", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": INSTRUCTIONS
                }),
            )?;
            continue;
        }
        if is_notification {
            continue;
        }
        match method {
            "ping" => result(&mut out, &id, json!({}))?,
            "tools/list" => result(&mut out, &id, json!({"tools": tools()}))?,
            "resources/list" => result(&mut out, &id, json!({"resources": []}))?,
            "prompts/list" => result(&mut out, &id, json!({"prompts": []}))?,
            "logging/setLevel" => result(&mut out, &id, json!({}))?,
            "tools/call" => {
                let params = object.get("params").cloned().unwrap_or(Value::Null);
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match dispatch(home, name, &args) {
                    Ok(text) => result(
                        &mut out,
                        &id,
                        json!({"content": [{"type": "text", "text": text}], "isError": false}),
                    )?,
                    Err(error) => result(
                        &mut out,
                        &id,
                        json!({"content": [{"type": "text", "text": format!("ERROR: {error}")}], "isError": true}),
                    )?,
                }
            }
            other => error(&mut out, &id, -32601, &format!("method not found: {other}"))?,
        }
    }
    Ok(())
}

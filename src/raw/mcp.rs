use super::{ingest, list, read, search, sql, IngestSummary, Policy, SearchOptions};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

const INSTRUCTIONS: &str =
    "Raw benchmark mode over per-session SQLite logs and a synced global FTS5 index. \
Use list, search, read, and query exactly like the Tardigrade sessions library. \
Search accepts raw SQLite FTS5 MATCH syntax. Turns are verbatim; no redaction or caps at ingest.";

fn tools() -> Value {
    json!([
        {
            "name": "list",
            "description": "List past conversation sessions in chronological order with sessionIndex, sessionId, date, turnCount, and preview.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "fromDate": {"type": "string"},
                    "toDate": {"type": "string"},
                    "cursor": {"type": "integer"},
                    "limit": {"type": "integer"}
                }
            }
        },
        {
            "name": "search",
            "description": "Full-text search with raw SQLite FTS5 MATCH syntax (porter unicode61; quoted phrases, AND, OR, NOT, prefix*). Lower scores rank better.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "sessionIds": {"type": "array", "items": {"type": "string"}},
                    "fromDate": {"type": "string"},
                    "toDate": {"type": "string"},
                    "role": {"type": "string", "enum": ["user", "assistant"]},
                    "limit": {"type": "integer"}
                },
                "required": ["query"]
            }
        },
        {
            "name": "read",
            "description": "Read verbatim turns from one session's SQLite database, optionally around a seq window.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sessionId": {"type": "string"},
                    "fromSeq": {"type": "integer"},
                    "toSeq": {"type": "integer"},
                    "limit": {"type": "integer"}
                },
                "required": ["sessionId"]
            }
        },
        {
            "name": "query",
            "description": "Run one read-only SQLite SELECT over the global index. Tables: sessions(session_id,session_index,date,turn_count,preview,db_file) and turns(id,session_id,session_index,date,seq,role,content).",
            "inputSchema": {
                "type": "object",
                "properties": {"sql": {"type": "string"}},
                "required": ["sql"]
            }
        },
        {
            "name": "refresh",
            "description": "Refresh the raw index from local session transcripts.",
            "inputSchema": {"type": "object", "properties": {}}
        }
    ])
}

fn string<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn integer(args: &Value, key: &str) -> Option<i64> {
    args.get(key).and_then(Value::as_i64)
}

fn with_policy(mut value: Value, policy: &Policy) -> Value {
    if let Value::Object(ref mut map) = value {
        map.insert(
            "policy".to_string(),
            serde_json::to_value(policy).unwrap_or(Value::Null),
        );
    }
    value
}

pub fn dispatch(home: &Path, name: &str, args: &Value, policy: &Policy) -> Result<String> {
    match name {
        "list" => {
            let result = list(
                home,
                string(args, "fromDate"),
                string(args, "toDate"),
                integer(args, "cursor"),
                integer(args, "limit").map(|v| v.max(0) as usize),
                policy,
            )?;
            Ok(serde_json::to_string(&with_policy(
                serde_json::to_value(result)?,
                policy,
            ))?)
        }
        "search" => {
            let ids: Vec<String> = args
                .get("sessionIds")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let result = search(
                home,
                &SearchOptions {
                    query: string(args, "query").unwrap_or(""),
                    session_ids: &ids,
                    from_date: string(args, "fromDate"),
                    to_date: string(args, "toDate"),
                    role: string(args, "role"),
                    limit: integer(args, "limit").map(|v| v.max(0) as usize),
                },
                policy,
            )?;
            Ok(serde_json::to_string(&with_policy(
                serde_json::to_value(result)?,
                policy,
            ))?)
        }
        "read" => {
            let result = read(
                home,
                string(args, "sessionId").unwrap_or(""),
                integer(args, "fromSeq"),
                integer(args, "toSeq"),
                integer(args, "limit").map(|v| v.max(0) as usize),
                policy,
            )?;
            Ok(serde_json::to_string(&with_policy(
                serde_json::to_value(result)?,
                policy,
            ))?)
        }
        "query" => {
            let result = sql(home, string(args, "sql").unwrap_or(""), policy)?;
            Ok(serde_json::to_string(&with_policy(
                serde_json::to_value(result)?,
                policy,
            ))?)
        }
        "refresh" => {
            let summary: IngestSummary = ingest(home, false, true, &[])?;
            Ok(serde_json::to_string(&summary)?)
        }
        other => Err(anyhow!("unknown tool: {other}")),
    }
}

fn send(out: &mut impl Write, value: &Value) -> Result<()> {
    writeln!(out, "{}", serde_json::to_string(value)?)?;
    out.flush()?;
    Ok(())
}

pub fn serve(home: &Path) -> Result<()> {
    let policy = Policy::default();
    let stdin = std::io::stdin();
    let mut input = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(_) => {
                send(
                    &mut out,
                    &json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}}),
                )?;
                continue;
            }
        };
        let Some(object) = request.as_object() else {
            send(
                &mut out,
                &json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"invalid request"}}),
            )?;
            continue;
        };
        let method = object.get("method").and_then(Value::as_str).unwrap_or("");
        let id = object.get("id").cloned().unwrap_or(Value::Null);
        let notification = !object.contains_key("id");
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
            send(
                &mut out,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": version,
                        "capabilities": {"tools": {"listChanged": false}},
                        "serverInfo": {"name": "agent-memory-raw", "version": env!("CARGO_PKG_VERSION")},
                        "instructions": INSTRUCTIONS
                    }
                }),
            )?;
            continue;
        }
        if notification {
            continue;
        }
        match method {
            "ping" => send(&mut out, &json!({"jsonrpc":"2.0","id":id,"result":{}}))?,
            "tools/list" => send(
                &mut out,
                &json!({"jsonrpc":"2.0","id":id,"result":{"tools":tools()}}),
            )?,
            "resources/list" => send(
                &mut out,
                &json!({"jsonrpc":"2.0","id":id,"result":{"resources":[]}}),
            )?,
            "prompts/list" => send(
                &mut out,
                &json!({"jsonrpc":"2.0","id":id,"result":{"prompts":[]}}),
            )?,
            "tools/call" => {
                let params = object.get("params").cloned().unwrap_or(Value::Null);
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match dispatch(home, name, &args, &policy) {
                    Ok(text) => send(
                        &mut out,
                        &json!({
                            "jsonrpc":"2.0","id":id,
                            "result":{"content":[{"type":"text","text":text}],"isError":false}
                        }),
                    )?,
                    Err(error) => send(
                        &mut out,
                        &json!({
                            "jsonrpc":"2.0","id":id,
                            "result":{"content":[{"type":"text","text":format!("ERROR: {error}")}],"isError":true}
                        }),
                    )?,
                }
            }
            other => send(
                &mut out,
                &json!({
                    "jsonrpc":"2.0","id":id,
                    "error":{"code":-32601,"message":format!("method not found: {other}")}
                }),
            )?,
        }
    }
    Ok(())
}

use agent_memory::db::Database;
use agent_memory::ingest::ingest;
use agent_memory::search::{read_session, run_sql, search, SearchOptions};
use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn fixture_home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let claude = root.join("claude");
    let omp = root.join("omp");
    let codex = root.join("codex");
    write(
        &claude.join("projects/p1/s1.jsonl"),
        concat!(
            r#"{"type":"user","sessionId":"sess-claude","cwd":"/work/alpha","timestamp":"2026-01-01T10:00:00Z","uuid":"u1","message":{"role":"user","content":"Investigate XYZZY_PINEAPPLE_42. OPENAI_API_KEY=sk-abcdefghijklmnopqrstuvwxyz123456 and Authorization: Bearer abcdefghijklmnopqrstuvwxyz"}}"#,
            "\n",
            r#"{"type":"assistant","sessionId":"sess-claude","cwd":"/work/alpha","timestamp":"2026-01-01T10:00:05Z","uuid":"a1","message":{"role":"assistant","model":"claude-opus-5-5","content":[{"type":"thinking","thinking":"The plan is simple."},{"type":"text","text":"I will inspect the config."},{"type":"tool_use","id":"t1","name":"bash","input":{"command":"cat ~/.env"}}]}}"#,
            "\n",
            r#"{"type":"user","sessionId":"sess-claude","cwd":"/work/alpha","timestamp":"2026-01-01T10:00:07Z","uuid":"u2","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"TYPESAFE_API_KEY=super-secret-value-1234567890\n-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA1234567890abcdef\n-----END RSA PRIVATE KEY-----"}]}}"#,
            "\n",
            r#"{"type":"user","sessionId":"sess-claude","cwd":"/work/alpha","timestamp":"2026-01-01T10:00:09Z","uuid":"u3","message":{"role":"user","content":"<system-reminder>NOISE_MARKER</system-reminder>What broke the deploy?"}}"#,
            "\n",
            r#"{"type":"assistant","sessionId":"sess-claude","cwd":"/work/alpha","timestamp":"2026-01-01T10:00:12Z","uuid":"a2","message":{"role":"assistant","content":"Found the fix: use the flux capacitor."}}"#,
        ),
    );
    write(
        &omp.join("agent/sessions/p/2026-01-02T00-00-00Z_omp-one.jsonl"),
        concat!(
            r#"{"type":"session","id":"omp-one","timestamp":"2026-01-02T00:00:00Z","cwd":"/work/beta"}"#,
            "\n",
            r#"{"type":"title","title":"OMP beta migration"}"#,
            "\n",
            r#"{"type":"message","id":"m1","timestamp":"2026-01-02T00:00:01Z","message":{"role":"user","content":[{"type":"text","text":"Search OMP_MARKER_9000 and tell me about the beta migration."}]}}"#,
            "\n",
            r#"{"type":"message","id":"m2","timestamp":"2026-01-02T00:00:02Z","message":{"role":"assistant","content":[{"type":"text","text":"Use the migration script in packages/beta."}]}}"#,
            "\n",
            r#"{"type":"message","id":"m3","timestamp":"2026-01-02T00:00:03Z","message":{"role":"toolResult","content":[{"type":"text","text":"SECRET_TOKEN=abcdefghijklmnopqrstuvwxyz1234"}]}}"#,
        ),
    );
    write(
        &codex.join("sessions/2026/01/01/rollout-x.jsonl"),
        concat!(
            r#"{"timestamp":"2026-01-01T09:00:00Z","type":"session_meta","payload":{"id":"codex-one","cwd":"/work/gamma","model_provider":"openai"}}"#,
            "\n",
            r#"{"timestamp":"2026-01-01T09:00:02Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>ENV_NOISE</environment_context>CODEX_MARKER_7 fix the sandbox"}]}}"#,
            "\n",
            r#"{"timestamp":"2026-01-01T09:00:03Z","type":"response_item","payload":{"type":"message","id":"c1","role":"assistant","content":[{"type":"output_text","text":"I will run the sandbox test."}]}}"#,
            "\n",
            r#"{"timestamp":"2026-01-01T09:00:04Z","type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{\"command\":\"make test\"}"}}"#,
        ),
    );
    write(
        &root.join("home/config.json"),
        &json!({
            "sources": {"claude": true, "omp": true, "codex": true, "opencode": false, "gemini": false},
            "paths": {
                "claude": claude.to_string_lossy(),
                "omp": omp.to_string_lossy(),
                "codex": codex.to_string_lossy()
            }
        })
        .to_string(),
    );
    temp
}

#[test]
fn ingests_redacts_searches_and_reads() {
    let temp = fixture_home();
    let home = temp.path().join("home");
    let summary = ingest(&home, false, true, &[]).unwrap();
    assert_eq!(summary.errors, 0);
    assert!(summary.turns >= 9, "turns={}", summary.turns);

    let db = Database::open_read(&home).unwrap();
    let hits = search(
        &db,
        &SearchOptions {
            query: "XYZZY_PINEAPPLE_42",
            harness: None,
            cwd: None,
            since: None,
            limit: 10,
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].sid, "claude:sess-claude");
    assert!(hits[0].snippet.as_deref().unwrap_or("").contains("XYZZY"));

    let text = read_session(&db, "claude:sess-claude", 1, 5, 24_000).unwrap();
    assert!(text.contains("flux capacitor"));
    assert!(text.contains("[REDACTED"));
    assert!(!text.contains("sk-abcdefghijklmnopqrstuvwxyz123456"));
    assert!(!text.contains("MIIEowIBAAKCAQEA1234567890abcdef"));
    assert!(!text.contains("NOISE_MARKER"));

    let hits = search(
        &db,
        &SearchOptions {
            query: "OMP_MARKER_9000",
            harness: Some("omp"),
            cwd: None,
            since: None,
            limit: 5,
        },
    )
    .unwrap();
    assert_eq!(hits[0].sid, "omp:omp-one");
    let hits = search(
        &db,
        &SearchOptions {
            query: "CODEX_MARKER_7",
            harness: Some("codex"),
            cwd: None,
            since: None,
            limit: 5,
        },
    )
    .unwrap();
    assert_eq!(hits[0].sid, "codex:codex-one");

    let leak: i64 = db
        .conn
        .query_row(
            "SELECT COUNT(*) FROM turns WHERE body||thinking||tools LIKE '%super-secret-value%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(leak, 0);
}

#[test]
fn ingest_is_idempotent() {
    let temp = fixture_home();
    let home = temp.path().join("home");
    let first = ingest(&home, false, true, &[]).unwrap();
    let second = ingest(&home, false, true, &[]).unwrap();
    assert_eq!(second.changed, 0, "unchanged files must be skipped");
    let db = Database::open_read(&home).unwrap();
    let turns: i64 = db
        .conn
        .query_row("SELECT COUNT(*) FROM turns", [], |row| row.get(0))
        .unwrap();
    assert_eq!(first.turns as i64, turns);
}

#[test]
fn sql_guard_rejects_writes() {
    let temp = fixture_home();
    let home = temp.path().join("home");
    ingest(&home, false, true, &[]).unwrap();
    assert!(run_sql(&home, "delete from turns", 200, Duration::from_secs(5)).is_err());
    let out = run_sql(
        &home,
        "with x as (select 1 as n) select * from x",
        200,
        Duration::from_secs(5),
    )
    .unwrap();
    assert!(out.contains('1'));
}

#[test]
fn mcp_stdio_smoke() {
    let temp = fixture_home();
    let home = temp.path().join("home");
    ingest(&home, false, true, &[]).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_agent-memory"))
        .arg("--home")
        .arg(&home)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let requests = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"search","arguments":{"query":"XYZZY_PINEAPPLE_42"}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"sql","arguments":{"query":"delete from turns"}}}),
    ];
    {
        let stdin = child.stdin.as_mut().unwrap();
        for request in requests {
            writeln!(stdin, "{request}").unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let messages: Vec<serde_json::Value> = stdout
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0]["result"]["serverInfo"]["name"], "agent-memory");
    let tools = messages[1]["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["name"] == "search"));
    assert!(messages[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("XYZZY_PINEAPPLE_42"));
    assert_eq!(messages[3]["result"]["isError"], true);
}

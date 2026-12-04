# Development

## Architecture

```text
src/
  adapters/        claude, omp, pi, codex, opencode, gemini, antigravity
  cli.rs           clap command surface
  config.rs        config.json defaults
  db.rs            schema, sessions, turns, FTS triggers
  discover.rs      harness and profile discovery
  export.rs        optional qmd Markdown digests
  ingest.rs        streaming import, redaction, caps
  install.rs       MCP registration
  mcp.rs           JSON-RPC stdio server (safe mode)
  raw/             per-session DBs, sync, raw MCP
  redact.rs        secret patterns
  render.rs        polished CLI search output
  search.rs        search, read, sessions, SQL, stats
  ui.rs            first-run output, progress, spinner
  util.rs          time, text, locking, paths
src/bin/
  agent-memory-bench.rs  reproducible raw-vs-safe benchmark
tests/
  integration.rs   end-to-end fixtures, raw semantics, MCP smoke tests
```

## Design rules

- One binary, no daemon. Safe and raw indexes are separate under the same data home.
- Append-only message identity: `UNIQUE(session_key, uid)` plus `INSERT OR IGNORE`.
- Sessions are keyed by file path so Claude subagent sidechains never overwrite each other.
- FTS columns are separated into `body`, `thinking`, and `tools`, weighted `1.0 / 0.5 / 0.35`.
- `sql` opens a read-only connection, validates the statement, wraps a row cap, and installs a deadline.
- The MCP server is newline-delimited JSON-RPC, written by hand, with no SDK dependency.
- Raw mode matches the benchmark index: per-session SQLite, watermark sync, `porter unicode61`, raw FTS5 MATCH.

## Checks

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Integration tests generate fixtures for five harnesses, assert redaction and noise removal, verify idempotent ingestion, exercise the read-only SQL guard, and drive the MCP server over stdio.

See [Contributing](../CONTRIBUTING.md) before sending a change.

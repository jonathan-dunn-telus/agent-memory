# agent-memory

**Your agents forget. Their logs don't.**

Local, lossless session memory for coding agents. One Rust binary, SQLite FTS5, no embeddings, no cloud. Search from the terminal or expose the same index as an MCP server.

[![CI](https://github.com/jonathan-dunn-telus/agent-memory/actions/workflows/ci.yml/badge.svg)](https://github.com/jonathan-dunn-telus/agent-memory/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/jonathan-dunn-telus/agent-memory)](https://github.com/jonathan-dunn-telus/agent-memory/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

```text
$ agent-memory search "typesafe gateway" --harness omp --limit 2

  ◆ agent-memory  search
    "typesafe gateway"  ·  omp  ·  2 sessions  ·  18 ms

   1  omp:01a1500f-6476-75dd-9222-1336828f5d23
      ~/orca/workspaces/open-inspect/gar  ·  20d ago  ·  41,530 turns
      ROAD: pi-durable-roadmap-chief
      › assistant #25295  … I also started the TypeSafe gateway change; it is not done yet…
      → agent-memory read omp:01a1500f-... --from 25293 --to 25307
```

Terminal styling is applied only on a TTY. `NO_COLOR=1` disables it, `FORCE_COLOR=1`
forces it, and `NO_ANIMATION=1` disables the search spinner. Piped output and
`--json` stay machine-readable.

## Why this works

Most agent memory systems compress at ingest time: an LLM extracts facts, summaries, or embeddings before the future query is known. That loses detail and adds a pipeline to maintain.

This tool does the opposite. It keeps the raw event log and defers compression to query time. The model searches, reads the exact turns, and refines. SQLite FTS5 gives cheap lexical recall; SQL gives aggregates. Stronger models write better queries, so the system scales with model intelligence instead of fighting it.

That is the thesis of [The bitter lesson for agent memory](https://hatchery.build/blog/the-bitter-lesson-for-agent-memory): raw logs plus agentic search beat specialised memory stores. This repository is a local, cross-harness implementation of that idea.

```mermaid
flowchart LR
  A[Claude Code JSONL] --> I[adapters + redaction]
  B[omp JSONL] --> I
  C[Codex JSONL] --> I
  D[OpenCode SQLite] --> I
  E[Gemini JSON] --> I
  I --> F[(SQLite<br/>turns + FTS5)]
  F --> G[CLI]
  F --> H[MCP stdio]
  H --> A2[Claude Code, omp, Codex...]
```

## Install

### One-line install (macOS / Linux)

```bash
curl -fsSL https://raw.githubusercontent.com/jonathan-dunn-telus/agent-memory/main/install.sh | sh
agent-memory install
```

`agent-memory install` detects installed harnesses, registers the MCP server, and runs the first import. Use `--dry-run` to inspect every change first.

### Cargo

```bash
cargo install --git https://github.com/jonathan-dunn-telus/agent-memory --locked
agent-memory install
```

### Build from source

```bash
git clone https://github.com/jonathan-dunn-telus/agent-memory
cd agent-memory
cargo build --release
./target/release/agent-memory install
```

The release binary is a single self-contained executable with bundled SQLite. No runtime, no Node, no Python, no database server.

## Quick start

```bash
agent-memory doctor                  # what was detected, DB size, registrations
agent-memory ingest                  # incremental import
agent-memory search "sandbox race"   # weighted FTS5 across all harnesses
agent-memory sessions --harness omp  # browse recent sessions
agent-memory read omp:01a1500f-... --from 25293 --to 25307
agent-memory sql "select harness,count(*) from sessions group by harness"
agent-memory mcp                     # MCP stdio server
```

Search is the product; `sql` is the escape hatch. The CLI and MCP server share the same query functions and the same database.

## First run

```text
$ agent-memory install
agent-memory 0.1.1
Data       ~/.agent-memory
Database   not created

Harnesses
  ✓ Claude Code  220 transcripts    ~/.claude/projects
  ✓ omp          9,048 transcripts  ~/.omp/agent/sessions
  ✓ Codex        226 transcripts    ~/.codex
  ✓ OpenCode     9 sessions         ~/.local/share/opencode/opencode.db
  – Gemini CLI   no sessions found

MCP registration
  ✓ Claude Code  updated
  ✓ Codex        updated
  ✓ OpenCode     updated
  ✓ omp          updated
  ✓ Gemini CLI   updated

Importing sessions
  ████████████████████████ 9,575/9,575 files · 1,252,535 turns · 311s
  ✓ 9,575 changed files · +1,252,535 turns · +5,219 sessions · 21,941 redactions · 310.8s

Ready. Start a new harness session and ask:
  "Search my past sessions for …"
```

Use `install --dry-run` to preview every change, `--verbose` to print full registration commands, or `--no-ingest` to skip the import.

## Supported harnesses

| Harness | Source | Status |
|---|---|---|
| Claude Code | `~/.claude/projects/**/*.jsonl` | tested |
| omp | `~/.omp/agent/sessions/**/*.jsonl` + profiles | tested |
| Codex | `~/.codex/{sessions,archived_sessions}/**/*.jsonl` | tested |
| OpenCode | `~/.local/share/opencode/opencode.db` | tested; session tables only |
| Gemini CLI | `~/.gemini/tmp/**/chats/*.json` | best effort |

The OpenCode adapter never reads `account` or `credential` tables. Paths can be overridden in `config.json` or with `CLAUDE_CONFIG_DIR`, `OMP_HOME`, `CODEX_HOME`, `OPENCODE_DATA`, `XDG_DATA_HOME`, and `GEMINI_HOME`.

## MCP

`agent-memory install` registers the server automatically using each harness's native command. Manual registration:

```bash
# Claude Code
claude mcp add --scope user agent-memory -- agent-memory mcp

# Codex
codex mcp add agent-memory -- agent-memory mcp

# OpenCode
opencode mcp add --global agent-memory -- agent-memory mcp
```

omp (`~/.omp/agent/mcp.json`):

```json
{
  "mcpServers": {
    "agent-memory": {
      "command": "/absolute/path/to/agent-memory",
      "args": ["mcp"]
    }
  }
}
```

Gemini CLI (`~/.gemini/settings.json`) uses the same `mcpServers` shape.

Tools exposed:

| Tool | Purpose |
|---|---|
| `search` | Weighted FTS5 across all sessions; returns snippets and read hints |
| `read` | Verbatim turn window with body, thinking, and tool output |
| `sessions` | Browse titles, dates, cwds, turn counts |
| `sql` | Read-only SELECT over `sessions` and `turns` |
| `refresh` | Run an incremental import now |

The server sends instructions telling the agent to search before asking the user to repeat prior context.

## Configuration

Optional file: `~/.agent-memory/config.json`.

```json
{
  "sources": {
    "claude": true,
    "omp": true,
    "codex": true,
    "opencode": true,
    "gemini": true
  },
  "paths": {
    "claude": "/custom/.claude"
  },
  "redact": true,
  "include_system": false,
  "max_body_chars": 32000,
  "max_thinking_chars": 16000,
  "max_tool_chars": 8000,
  "refresh_seconds": 300,
  "max_results": 10
}
```

`refresh_seconds: 0` disables automatic refresh. Set `AGENT_MEMORY_HOME` to move the database.

## Privacy and filtering

Everything stays on the machine. There is no network code and no telemetry.

Before text reaches SQLite or FTS, the importer:

- redacts private keys, cloud keys, GitHub/Slack/npm/HuggingFace tokens, JWTs, bearer headers, env-style secrets, quoted passwords, and URL token parameters;
- strips `<system-reminder>`, `<environment_context>`, and permission/system prompt blocks;
- strips ANSI escapes, control characters, and long base64 blobs;
- caps body, thinking, and tool text per turn;
- skips system/developer roles by default;
- creates the database with `0600` permissions and the home directory with `0700`.

Redaction is pattern-based. It reduces accidental exposure; it is not a guarantee. Do not sync the database to a shared machine or commit it.

## Performance

Measured on an Apple Silicon laptop against real local history. Full rebuild includes JSONL parsing, redaction, caps, SQLite writes, and an FTS5 rebuild:

| Metric | Value |
|---|---|
| Indexed history | **1.25M turns**, 5,215 sessions, 4.6 GB SQLite |
| Full rebuild | **4m38s–5m11s** from 9.5 GB of JSONL |
| Incremental import | **1–3 s** for 9,570 files (a handful changed) |
| Warm search | **10–20 ms** |
| Binary size | **3.8 MB** |
| Dependencies at runtime | **none** |

The Rust importer streams JSONL, uses prepared statements, commits per file, and uses FTS5 external-content triggers. No per-turn LLM calls are made.

## How it is built

```text
src/
  adapters/        claude, omp, codex, opencode, gemini
  cli.rs           clap command surface
  config.rs        config.json defaults
  db.rs            schema, sessions, turns, FTS triggers
  discover.rs      harness and profile discovery
  export.rs        optional qmd Markdown digests
  ingest.rs        streaming import, redaction, caps
  install.rs       MCP registration
  mcp.rs           JSON-RPC stdio server
  redact.rs        secret patterns
  search.rs        search, read, sessions, SQL, stats
  ui.rs            first-run output and import progress
  util.rs          time, text, locking, paths
tests/
  integration.rs   end-to-end fixtures and MCP smoke test
```

Design rules:

- One binary, one database, no daemon.
- Append-only message identity: `UNIQUE(session_key, uid)` plus `INSERT OR IGNORE`.
- Sessions are keyed by file path so Claude subagent sidechains never overwrite each other.
- FTS columns are separated into `body`, `thinking`, and `tools`, weighted `1.0 / 0.5 / 0.35`.
- `sql` opens a read-only connection, validates the statement, wraps a row cap, and installs a deadline.
- The MCP server is newline-delimited JSON-RPC, written by hand, with no SDK dependency.

## Development

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Integration tests generate fixtures for three harnesses, assert redaction and noise removal, verify idempotent ingestion, exercise the read-only SQL guard, and drive the MCP server over stdio.

To add a harness: implement an adapter in `src/adapters/`, return `ParsedSession` values, register discovery in `src/discover.rs`, and add a fixture test.

## Limitations

- Lexical recall, not semantic recall. If you know the words, FTS5 is excellent. For fuzzy conceptual recall, `agent-memory export` writes per-session Markdown digests that qmd can index.
- Redaction is regex-based, not a DLP system.
- Gemini support is best effort because its chat format has changed across releases.
- The SQL tool is a local escape hatch, not a multi-tenant query service.
- The database is derived data. Source transcripts remain the source of truth.

## License

MIT. See [LICENSE](LICENSE).

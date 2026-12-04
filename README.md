# agent-memory

**Your agents forget. Their logs don't.**

Local, agentic session memory for coding agents. One Rust binary, SQLite FTS5, no embeddings, no cloud. Safe by default; benchmark-parity raw mode when you need verbatim logs.

[![CI](https://github.com/jonathan-dunn-telus/agent-memory/actions/workflows/ci.yml/badge.svg)](https://github.com/jonathan-dunn-telus/agent-memory/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/jonathan-dunn-telus/agent-memory)](https://github.com/jonathan-dunn-telus/agent-memory/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

```text
$ agent-memory search "typesafe gateway" --harness omp --limit 2

  ◆ agent-memory  search
    "typesafe gateway"  ·  omp  ·  2 sessions  ·  18 ms

   1  omp:01a1500f-6476-75dd-9222-1336828f5d23
      ~/orca/workspaces/open-inspect/gar  ·  20d ago  ·  41,530 turns
      › assistant #25295  … I also started the TypeSafe gateway change…
      → agent-memory read omp:01a1500f-... --from 25293 --to 25307
```

## Why this works

Most agent memory systems compress at ingest time. They extract facts or embeddings before the future query is known, which loses detail and adds a pipeline to maintain. This tool keeps the raw event log and defers compression to query time: search, read the exact turns, then refine.

SQLite FTS5 gives cheap lexical recall; SQL gives aggregates. Stronger models write better queries, so the system scales with model intelligence instead of fighting it.

## Install

```bash
# macOS / Linux: install, register MCP, and import in one command
curl -fsSL https://raw.githubusercontent.com/jonathan-dunn-telus/agent-memory/main/install.sh | sh
```

The installer downloads the binary, then runs `agent-memory install` to detect harnesses, register MCP, and import existing sessions.

For the binary only:

```bash
curl -fsSL https://raw.githubusercontent.com/jonathan-dunn-telus/agent-memory/main/install.sh | SETUP=0 sh
```

```bash
# Cargo
cargo install --git https://github.com/jonathan-dunn-telus/agent-memory --locked
agent-memory install
```

The release binary is self-contained: no runtime, Node, Python, or database server. Windows users download the release `.zip` and run `agent-memory install`.

## Uninstall

```bash
curl -fsSL https://raw.githubusercontent.com/jonathan-dunn-telus/agent-memory/main/uninstall.sh | sh
```

Use `KEEP_DATA=1` to preserve the index or `DRY_RUN=1` to preview changes.

## Quick start

```bash
agent-memory doctor                  # detection, DB size, registrations
agent-memory ingest                  # incremental import
agent-memory search "sandbox race"   # weighted FTS5 across all harnesses
agent-memory sessions --harness omp  # browse recent sessions
agent-memory read omp:01a1500f-... --from 25293 --to 25307
agent-memory sql "select harness,count(*) from sessions group by harness"
agent-memory mcp                     # MCP stdio server
```

Search is the product; `sql` is the escape hatch. The CLI and MCP server share the same database.

## Harnesses

| Harness | Source |
|---|---|
| Claude Code | `~/.claude/projects/**/*.jsonl` |
| omp | `~/.omp/agent/sessions/**/*.jsonl` |
| Codex | `~/.codex/{sessions,archived_sessions}/**/*.jsonl` |
| OpenCode | `~/.local/share/opencode/opencode.db` |
| Gemini CLI | `~/.gemini/tmp/**/chats/*.json` |
| pi | `~/.pi/agent/sessions/**/*.jsonl` |
| Antigravity | `~/.gemini/antigravity/conversation_summaries.db` |

All adapters support safe and raw modes. See [Harnesses](docs/harnesses.md) for status, overrides, and adding a new adapter.

## Two modes

| | Safe (default) | Raw (`--raw`) |
|---|---|---|
| Storage | One `memory.sqlite` | Per-session SQLite + synced global index |
| Text | Redacted, cleaned, capped | Verbatim; no redaction or caps |
| FTS5 | Weighted `body`/`thinking`/`tools` | One `content` column, `porter unicode61` |
| Query syntax | Quoted terms, safe OR fallback | Raw FTS5 MATCH: phrases, `AND`, `OR`, `NOT`, `prefix*` |
| MCP tools | `search`, `read`, `sessions`, `sql`, `refresh` | `list`, `search`, `read`, `query`, `refresh` |

```bash
agent-memory ingest
agent-memory search "typesafe gateway"

agent-memory --raw ingest --full
agent-memory --raw search 'kong AND auth'
agent-memory --raw read claude:b96d252a --from 0 --to 20
agent-memory --raw mcp
```

**Raw mode is intentionally verbatim.** It stores secrets, system reminders, tool output, and full turn text. Use it for benchmarking or controlled experiments, not on a shared machine. See [Raw mode](docs/raw-mode.md).

## Documentation

| Guide | Contents |
|---|---|
| [Harnesses](docs/harnesses.md) | Source paths, status, environment overrides |
| [Raw mode](docs/raw-mode.md) | Storage model, commands, warnings |
| [MCP](docs/mcp.md) | Manual registration and tool reference |
| [Configuration](docs/configuration.md) | Config file, filtering, privacy, performance |
| [Benchmarks](docs/benchmarks.md) | Synthetic and real-corpus results |
| [Development](docs/development.md) | Architecture, design rules, checks |

## Limitations

- Lexical recall, not semantic recall. Use `agent-memory export` and qmd for fuzzy conceptual recall.
- Redaction is regex-based, not a DLP system. Raw mode bypasses it.
- Gemini support is best effort; its chat format changes across releases.
- Antigravity reads its local search index only. Cloud-only history is not fetched.
- The database is derived data. Source transcripts remain the source of truth.

## License

MIT. See [LICENSE](LICENSE).

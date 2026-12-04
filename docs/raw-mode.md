# Raw mode

Safe mode is the default. Raw mode is opt-in and exists for benchmark parity and verbatim experiments.

| | Safe (default) | Raw (`--raw`) |
|---|---|---|
| Storage | One `memory.sqlite` | Per-session SQLite logs + synced global `index.sqlite` |
| Text | Redacted, cleaned, capped | Verbatim; no redaction or caps |
| FTS5 | Weighted `body`/`thinking`/`tools`, `unicode61` | One `content` column, `porter unicode61` |
| Query syntax | Quoted terms with safe OR fallback | Raw SQLite FTS5 MATCH: phrases, `AND`, `OR`, `NOT`, `prefix*` |
| MCP tools | `search`, `read`, `sessions`, `sql`, `refresh` | `list`, `search`, `read`, `query`, `refresh` |
| Use case | Daily local memory | Benchmark parity and verbatim experiments |

## Commands

```bash
# Safe daily index
agent-memory ingest
agent-memory search "typesafe gateway"

# Raw index, stored separately under ~/.agent-memory/raw
agent-memory --raw ingest --full
agent-memory --raw search 'kong AND auth'
agent-memory --raw sessions --from-date 2026-01-01 --limit 50
agent-memory --raw read claude:b96d252a --from 0 --to 20
agent-memory --raw sql "select count(*) as n from turns"
agent-memory --raw mcp
```

## Warning

**Raw mode is intentionally verbatim.** It stores secrets, system reminders, tool output, and full turn text. Use it for benchmarking or controlled experiments, not as the default on a shared machine.

Raw sessions are treated as immutable during sync. Rewriting old turns requires `agent-memory --raw ingest --full`.

## Benchmarks

See [Benchmarks](benchmarks.md) for reproducible raw-vs-safe results.

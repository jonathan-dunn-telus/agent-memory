# Changelog

## 0.1.0 — 2026-12-03

- Initial Rust release.
- Adapters for Claude Code, omp, Codex, OpenCode, and Gemini CLI.
- SQLite FTS5 index with weighted `body`, `thinking`, and `tools` columns.
- CLI: `doctor`, `ingest`, `search`, `read`, `sessions`, `sql`, `stats`, `export`, `mcp`, `install`.
- MCP stdio server with `search`, `read`, `sessions`, `sql`, and `refresh`.
- Redaction of keys, tokens, JWTs, private keys, auth headers, and env-style secrets.
- Noise filtering for system reminders, environment blocks, ANSI, and base64 blobs.
- Automatic harness registration and incremental import.

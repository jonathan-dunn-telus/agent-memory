# Changelog

## 0.1.2 — 2026-12-04

- Redesigned terminal search results: hierarchy, relative timestamps, turn counts, dim metadata, colored roles and highlighted matches.
- Added a short braille spinner for CLI searches; suppressed on non-TTYs, CI, and `NO_ANIMATION=1`.
- Honor `NO_COLOR`, `CLICOLOR=0`, `FORCE_COLOR=1`, and `CLICOLOR_FORCE=1`.
- Added `--json`-friendly plain rendering; MCP output remains unstyled.

## 0.1.1 — 2026-12-03

- First-run installer now shows harness detection, MCP registration status, and live import progress.
- Claude and Codex registrations are replaced on upgrade instead of being skipped.
- `install --verbose` prints full registration commands; `--dry-run` remains side-effect free.
- Requires Rust 1.85 (edition 2024 dependency baseline).

## 0.1.0 — 2026-12-03

- Initial Rust release.
- Adapters for Claude Code, omp, Codex, OpenCode, and Gemini CLI.
- SQLite FTS5 index with weighted `body`, `thinking`, and `tools` columns.
- CLI: `doctor`, `ingest`, `search`, `read`, `sessions`, `sql`, `stats`, `export`, `mcp`, `install`.
- MCP stdio server with `search`, `read`, `sessions`, `sql`, and `refresh`.
- Redaction of keys, tokens, JWTs, private keys, auth headers, and env-style secrets.
- Noise filtering for system reminders, environment blocks, ANSI, and base64 blobs.
- Automatic harness registration and incremental import.

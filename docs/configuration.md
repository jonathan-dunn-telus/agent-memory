# Configuration

Optional file: `~/.agent-memory/config.json`.

```json
{
  "sources": {
    "claude": true,
    "omp": true,
    "codex": true,
    "opencode": true,
    "gemini": true,
    "pi": true,
    "antigravity": true
  },
  "paths": {
    "claude": "/custom/.claude",
    "pi": "/custom/.pi",
    "antigravity": "/custom/antigravity"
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

Discovery also honors `CLAUDE_CONFIG_DIR`, `OMP_HOME`, `PI_HOME`, `CODEX_HOME`, `GEMINI_HOME`, and `ANTIGRAVITY_HOME`.

## Privacy and filtering

Everything stays on the machine. There is no network code and no telemetry.

Safe mode applies the following before text reaches SQLite or FTS. **Raw mode bypasses all of it.**

- Redacts private keys, cloud keys, GitHub/Slack/npm/HuggingFace tokens, JWTs, bearer headers, env-style secrets, quoted passwords, and URL token parameters.
- Strips `<system-reminder>`, `<environment_context>`, and permission/system prompt blocks.
- Strips ANSI escapes, control characters, and long base64 blobs.
- Caps body, thinking, and tool text per turn.
- Skips system/developer roles by default.
- Creates the database with `0600` permissions and the home directory with `0700`.

Redaction is pattern-based. It reduces accidental exposure; it is not a guarantee. Do not sync the database to a shared machine or commit it. Raw mode is intentionally verbatim, including secrets and system reminders.

## Performance

Measured on an Apple Silicon laptop against real local history. Full rebuild includes JSONL parsing, redaction, caps, SQLite writes, and an FTS5 rebuild:

| Metric | Value |
|---|---:|
| Indexed history | 1.25M turns, 5,215 sessions, 4.6 GB SQLite |
| Full rebuild | 4m38s–5m11s from 9.5 GB of JSONL |
| Incremental import | 1–3 s for 9,570 files |
| Warm search | 10–20 ms |
| Binary size | 3.8 MB |
| Dependencies at runtime | none |

The importer streams JSONL, uses prepared statements, commits per file, and uses FTS5 external-content triggers. No per-turn LLM calls are made.

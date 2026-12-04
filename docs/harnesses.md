# Supported harnesses

| Harness | Source | Status |
|---|---|---|
| Claude Code | `~/.claude/projects/**/*.jsonl` | tested |
| omp | `~/.omp/agent/sessions/**/*.jsonl` + profiles | tested |
| Codex | `~/.codex/{sessions,archived_sessions}/**/*.jsonl` | tested |
| OpenCode | `~/.local/share/opencode/opencode.db` | tested; session tables only |
| Gemini CLI | `~/.gemini/tmp/**/chats/*.json` | best effort |
| pi | `~/.pi/agent/sessions/**/*.jsonl` | tested; same JSONL shape as omp |
| Antigravity | `~/.gemini/antigravity/conversation_summaries.db` | fixture-tested local search index |

The OpenCode adapter never reads `account` or `credential` tables. Paths can be overridden in `config.json` or with `CLAUDE_CONFIG_DIR`, `OMP_HOME`, `PI_HOME`, `CODEX_HOME`, `OPENCODE_DATA`, `XDG_DATA_HOME`, `GEMINI_HOME`, and `ANTIGRAVITY_HOME`.

## Notes

- Gemini support is best effort because its chat format has changed across releases.
- Antigravity reads its local search index only. An empty `conversation_summaries.db` means there are no local conversations to import; cloud-only history is not fetched.
- Raw mode supports the same adapters through `agent-memory --raw ingest`.

## Adding a harness

1. Add a parser in `src/adapters/` that returns `Vec<ParsedSession>`.
2. Register the adapter in `src/adapters/mod.rs`.
3. Add discovery roots in `src/discover.rs`.
4. Add a fixture and a test in `tests/integration.rs`.
5. Document the source path and status here.

Adapters must be streaming, tolerate malformed JSONL lines, and never read credential stores. Redaction and size caps happen centrally in `src/ingest.rs`; adapters return raw text.

# Contributing

Issues and pull requests are welcome.

## Before submitting

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Adding a harness

1. Add a parser in `src/adapters/` that returns `Vec<ParsedSession>`.
2. Register the adapter in `src/adapters/mod.rs`.
3. Add discovery roots in `src/discover.rs`.
4. Add a fixture and a test in `tests/integration.rs`.
5. Document the source path and status in `docs/harnesses.md`.

Adapters must be streaming, tolerate malformed JSONL lines, and never read credential stores. Redaction and size caps happen centrally in `src/ingest.rs`; adapters return raw text.

## Design constraints

- One binary, no daemon, no runtime dependency. Safe and raw indexes are separate SQLite stores.
- No network calls in the server or importer.
- Read-only SQL only.
- Keep the schema append-only: `UNIQUE(session_key, uid)` and `INSERT OR IGNORE`.
- Prefer standard library and small, audited crates.

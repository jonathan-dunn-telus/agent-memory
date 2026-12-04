# Benchmarks

Two different measurements matter:

1. **A reproducible synthetic benchmark** for raw-mode parity and query syntax.
2. **A real local corpus** for ingest scale and warm search behavior.

These are not the article’s benchmark scores. They measure this implementation on its own machine.

## Reproduce the synthetic benchmark

```bash
cargo run --release --bin agent-memory-bench
```

The binary creates a temporary corpus of **100 sessions × 40 turns = 4,000 turns** and indexes it twice:

- **raw mode**: per-session SQLite logs, synced global index, `porter unicode61` FTS5, raw MATCH syntax;
- **safe mode**: weighted `body`/`thinking`/`tools` FTS5, redaction, ingest caps.

It then runs 30 planted-term queries and a prefix query.

### Results

Environment: Apple Silicon macOS, Rust 1.100, release build, bundled SQLite.

| Metric | raw mode | safe mode |
|---|---:|---:|
| Full ingest | 72.4 ms | 50.1 ms |
| Ingested turns | 4,000 | 4,000 |
| Index size | 2.6 MB | 2.6 MB |
| Search p50 | 0.10 ms | 0.24 ms |
| Search p95 | 0.11 ms | 0.31 ms |
| Recall@10, 30 planted terms | 30/30 | 30/30 |
| Prefix query `needle042*` | 5 hits | 0 hits |

Raw ingest is slower because it writes one SQLite database per session and then syncs the global index. Raw search is faster because the benchmark uses a single-column FTS5 index with raw MATCH syntax, while safe search carries three weighted columns and sanitizes the query.

The prefix result is the important behavioral difference: raw mode passes `needle042*` to SQLite FTS5, so prefix matching works. Safe mode quotes it as a literal token, so it returns no hits.

## Real local corpus

Measured on the developer’s machine against real session history:

| Metric | Value |
|---|---:|
| Sessions | 5,219 |
| Turns | 1,252,535 |
| Safe SQLite index | 4.58 GB |
| Fresh full import | 310.8 s |
| Incremental import | 1–3 s |
| Warm CLI search | 6–20 ms |
| Binary size | 3.8 MB |

## Caveats

- The synthetic corpus is short-turn, uniform text. It measures overhead and FTS behavior, not answer quality on LongMemEval, BEAM, or DolphinBench.
- Raw mode intentionally stores verbatim turns. Do not benchmark it against a corpus containing secrets you would not put on disk.
- The article’s published numbers use their Tardigrade setup and their model/prompt/grader configuration. This repository implements the same retrieval design, not their harness.

# Benchmarks

The reproducible benchmark lives in [`src/bin/agent-memory-bench.rs`](../src/bin/agent-memory-bench.rs).

```bash
cargo run --release --bin agent-memory-bench
```

It generates a temporary 100-session, 4,000-turn corpus and compares raw and safe modes. Results and caveats are recorded in [`docs/benchmarks.md`](../docs/benchmarks.md).

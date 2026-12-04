//! pi uses the same session JSONL shape as omp. The model field is the only
//! meaningful difference, and the OMP parser already falls back to the first
//! user turn when metadata is absent.
use super::{omp, ParsedSession};
use anyhow::Result;
use std::path::Path;

pub fn parse(path: &Path) -> Result<Vec<ParsedSession>> {
    omp::parse(path)
}

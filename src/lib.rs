pub mod adapters;
pub mod cli;
pub mod config;
pub mod db;
pub mod discover;
pub mod export;
pub mod ingest;
pub mod install;
pub mod mcp;
pub mod raw;
pub mod redact;
pub mod render;
pub mod search;
pub mod ui;
pub mod util;

pub use cli::{run, Cli};

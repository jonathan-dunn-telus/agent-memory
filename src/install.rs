use crate::config::Config;
use crate::ingest::ingest;
use crate::util::{ensure_home, home_dir, quote_command, read_json, which, write_json_atomic};
use anyhow::Result;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn mcp_command(home: &Path) -> Vec<String> {
    let exe = std::env::current_exe()
        .unwrap_or_else(|_| PathBuf::from("agent-memory"))
        .to_string_lossy()
        .to_string();
    let mut command = vec![exe];
    let standard = home_dir().join(".agent-memory");
    if home != standard {
        command.push("--home".to_string());
        command.push(home.to_string_lossy().to_string());
    }
    command.push("mcp".to_string());
    command
}

fn command_entry(command: &[String]) -> Value {
    json!({
        "command": command[0],
        "args": command[1..],
    })
}

fn run_quiet(parts: &[String]) {
    if parts.is_empty() {
        return;
    }
    let mut command = Command::new(&parts[0]);
    command.args(&parts[1..]);
    let _ = command.output();
}

fn run_add(label: &str, parts: &[String]) -> bool {
    let mut command = Command::new(&parts[0]);
    command.args(&parts[1..]);
    match command.output() {
        Ok(output) if output.status.success() => {
            println!("{label}: registered");
            true
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let message = stderr
                .lines()
                .chain(stdout.lines())
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("already registered or failed");
            println!("{label}: skipped: {message}");
            false
        }
        Err(error) => {
            println!("{label}: skipped: {error}");
            false
        }
    }
}

pub fn registered() -> Vec<(&'static str, bool)> {
    let home = home_dir();
    let mut result = Vec::new();

    let omp = home.join(".omp/agent/mcp.json");
    result.push((
        "omp",
        read_json(&omp)
            .and_then(|value| {
                value
                    .get("mcpServers")
                    .and_then(|servers| servers.get("agent-memory"))
                    .map(|_| ())
            })
            .is_some(),
    ));

    let codex = home.join(".codex/config.toml");
    result.push((
        "codex",
        std::fs::read_to_string(codex)
            .map(|text| text.contains("[mcp_servers.agent-memory]"))
            .unwrap_or(false),
    ));

    let claude = home.join(".claude.json");
    result.push((
        "claude",
        std::fs::read_to_string(claude)
            .map(|text| text.contains("\"agent-memory\""))
            .unwrap_or(false),
    ));

    let opencode = home.join(".config/opencode/opencode.jsonc");
    let opencode_json = home.join(".config/opencode/opencode.json");
    result.push((
        "opencode",
        std::fs::read_to_string(opencode)
            .or_else(|_| std::fs::read_to_string(opencode_json))
            .map(|text| text.contains("\"agent-memory\""))
            .unwrap_or(false),
    ));

    let gemini = home.join(".gemini/settings.json");
    result.push((
        "gemini",
        std::fs::read_to_string(gemini)
            .map(|text| text.contains("agent-memory"))
            .unwrap_or(false),
    ));
    result
}

fn add_to_json(label: &str, path: &Path, key_path: &[&str], entry: &Value, dry_run: bool) -> bool {
    println!("{label}: {}", path.display());
    if dry_run {
        println!("  {}", serde_json::to_string(entry).unwrap_or_default());
        return false;
    }
    if path.exists() {
        let Some(mut data) = read_json(path) else {
            println!("  skipped: existing file is not valid JSON; not overwriting");
            return false;
        };
        let mut cursor = &mut data;
        for key in key_path {
            let object = match cursor {
                Value::Object(map) => map,
                _ => {
                    println!("  skipped: unexpected JSON shape");
                    return false;
                }
            };
            cursor = object
                .entry((*key).to_string())
                .or_insert_with(|| json!({}));
        }
        let Some(object) = cursor.as_object_mut() else {
            println!("  skipped: unexpected JSON shape");
            return false;
        };
        object.insert("agent-memory".to_string(), entry.clone());
        if let Err(error) = write_json_atomic(path, &data) {
            println!("  skipped: {error}");
            return false;
        }
    } else {
        let data = json!({"mcpServers": {"agent-memory": entry}});
        if let Err(error) = write_json_atomic(path, &data) {
            println!("  skipped: {error}");
            return false;
        }
    }
    println!("  registered (backup written)");
    true
}

pub fn install(home: &Path, dry_run: bool, no_ingest: bool) -> Result<()> {
    if !dry_run {
        ensure_home(home)?;
    }
    let command = mcp_command(home);
    println!("agent-memory {}", env!("CARGO_PKG_VERSION"));
    println!("home: {}", home.display());
    println!("mcp command: {}", quote_command(&command));
    println!();
    if dry_run {
        println!("dry run; no files changed.\n");
    }
    let mut wrote = 0;

    if let Some(claude) = which("claude") {
        let mut parts = vec![
            claude.to_string_lossy().to_string(),
            "mcp".to_string(),
            "add".to_string(),
            "--scope".to_string(),
            "user".to_string(),
            "agent-memory".to_string(),
            "--".to_string(),
        ];
        parts.extend(command.clone());
        println!("Claude Code: {}", quote_command(&parts));
        if !dry_run {
            run_quiet(&[
                claude.to_string_lossy().to_string(),
                "mcp".to_string(),
                "remove".to_string(),
                "--scope".to_string(),
                "user".to_string(),
                "agent-memory".to_string(),
            ]);
            if run_add("Claude Code", &parts) {
                wrote += 1;
            }
        }
    } else {
        println!("Claude Code: not detected");
    }

    if let Some(codex) = which("codex") {
        let mut parts = vec![
            codex.to_string_lossy().to_string(),
            "mcp".to_string(),
            "add".to_string(),
            "agent-memory".to_string(),
            "--".to_string(),
        ];
        parts.extend(command.clone());
        println!("Codex: {}", quote_command(&parts));
        if !dry_run {
            run_quiet(&[
                codex.to_string_lossy().to_string(),
                "mcp".to_string(),
                "remove".to_string(),
                "agent-memory".to_string(),
            ]);
            if run_add("Codex", &parts) {
                wrote += 1;
            }
        }
    } else {
        println!("Codex: not detected");
    }

    if let Some(opencode) = which("opencode") {
        let mut parts = vec![
            opencode.to_string_lossy().to_string(),
            "mcp".to_string(),
            "add".to_string(),
            "--global".to_string(),
            "agent-memory".to_string(),
            "--".to_string(),
        ];
        parts.extend(command.clone());
        println!("OpenCode: {}", quote_command(&parts));
        if !dry_run && run_add("OpenCode", &parts) {
            wrote += 1;
        }
    } else {
        println!("OpenCode: not detected");
    }

    let omp = home_dir().join(".omp/agent/mcp.json");
    if omp.exists() || home_dir().join(".omp").exists() {
        if add_to_json(
            "omp",
            &omp,
            &["mcpServers"],
            &command_entry(&command),
            dry_run,
        ) {
            wrote += 1;
        }
    } else {
        println!("omp: not detected");
    }

    let gemini = home_dir().join(".gemini/settings.json");
    if gemini.exists() {
        if add_to_json(
            "Gemini CLI",
            &gemini,
            &["mcpServers"],
            &command_entry(&command),
            dry_run,
        ) {
            wrote += 1;
        }
    } else {
        println!("Gemini CLI: not detected");
    }

    println!();
    if !dry_run && wrote == 0 {
        println!("No harness registrations were written. Add this JSON to any MCP client:");
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "mcpServers": {"agent-memory": command_entry(&command)}
            }))?
        );
    }
    if !dry_run && !no_ingest {
        println!();
        println!("First ingest (this can take a few minutes)…");
        ingest(home, false, false, &[])?;
    } else if dry_run {
        println!(
            "After installing: {} --home {} ingest",
            command[0],
            home.display()
        );
    }
    let _ = Config::load(home);
    Ok(())
}

use crate::config::Config;
use crate::db::Database;
use crate::discover::{discover, Source};
use crate::ingest::{ingest_with_progress, summary_line};
use crate::ui::{self, Reporter};
use crate::util::{
    db_path, ensure_home, home_dir, quote_command, read_json, which, write_json_atomic,
};
use anyhow::{anyhow, Result};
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

fn run_add(parts: &[String]) -> Result<(), String> {
    let mut command = Command::new(&parts[0]);
    command.args(&parts[1..]);
    match command.output() {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let message = stderr
                .lines()
                .chain(stdout.lines())
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("command failed");
            Err(message.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn register_cli(
    label: &str,
    binary: &Path,
    add_args: &[String],
    remove_args: Option<&[String]>,
    command: &[String],
    dry_run: bool,
    verbose: bool,
) -> bool {
    let mut parts = vec![binary.to_string_lossy().to_string()];
    parts.extend(add_args.iter().cloned());
    parts.extend(command.iter().cloned());
    if dry_run {
        ui::item('→', label, "would register");
        if verbose {
            println!("      {}", quote_command(&parts));
        }
        return false;
    }
    let remove_parts = remove_args.map(|args| {
        let mut parts = vec![binary.to_string_lossy().to_string()];
        parts.extend(args.iter().cloned());
        parts
    });
    if let Some(remove_parts) = &remove_parts {
        run_quiet(remove_parts);
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let mut result = run_add(&parts);
    if result.is_err() {
        if let Some(remove_parts) = &remove_parts {
            // Claude Code can see a stale config immediately after removal.
            // Retry once with a fresh removal.
            run_quiet(remove_parts);
            std::thread::sleep(std::time::Duration::from_millis(250));
            result = run_add(&parts);
        }
    }
    match result {
        Ok(()) => {
            ui::item('✓', label, "updated");
            if verbose {
                println!("      {}", quote_command(&parts));
            }
            true
        }
        Err(error) => {
            ui::item('!', label, &format!("skipped: {error}"));
            false
        }
    }
}

fn find_bin(name: &str, extras: &[PathBuf]) -> Option<PathBuf> {
    which(name).or_else(|| extras.iter().find(|path| path.is_file()).cloned())
}

fn source_root(adapter: &str, path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        let name = ancestor.file_name().and_then(|value| value.to_str());
        let parent = ancestor
            .parent()
            .and_then(|value| value.file_name())
            .and_then(|value| value.to_str());
        let matched = match adapter {
            "claude" => name == Some("projects"),
            "omp" => name == Some("sessions") && parent == Some("agent"),
            "pi" => name == Some("sessions") && parent == Some("agent"),
            "codex" => name == Some(".codex"),
            "gemini" => name == Some(".gemini"),
            "antigravity" => name == Some("antigravity"),
            _ => false,
        };
        if matched {
            return ancestor.to_path_buf();
        }
    }
    path.parent().unwrap_or(path).to_path_buf()
}

fn add_to_json(path: &Path, key_path: &[&str], entry: &Value) -> Result<()> {
    if path.exists() {
        let text = std::fs::read_to_string(path)?;
        let mut data = if text.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&text)
                .map_err(|_| anyhow!("existing file is not valid JSON; not overwriting"))?
        };
        let mut cursor = &mut data;
        for key in key_path {
            let object = cursor
                .as_object_mut()
                .ok_or_else(|| anyhow!("unexpected JSON shape"))?;
            cursor = object
                .entry((*key).to_string())
                .or_insert_with(|| json!({}));
        }
        let object = cursor
            .as_object_mut()
            .ok_or_else(|| anyhow!("unexpected JSON shape"))?;
        object.insert("agent-memory".to_string(), entry.clone());
        write_json_atomic(path, &data)
    } else {
        write_json_atomic(path, &json!({"mcpServers": {"agent-memory": entry}}))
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

    let pi = home.join(".pi/agent/mcp.json");
    result.push((
        "pi",
        std::fs::read_to_string(pi)
            .map(|text| text.contains("agent-memory"))
            .unwrap_or(false),
    ));

    let antigravity = home.join(".gemini/config/mcp_config.json");
    result.push((
        "antigravity",
        read_json(&antigravity)
            .and_then(|value| {
                value
                    .get("mcpServers")
                    .and_then(|servers| servers.get("agent-memory"))
                    .map(|_| ())
            })
            .is_some(),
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

fn human_size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

fn database_summary(home: &Path) -> String {
    let path = db_path(home);
    if !path.exists() {
        return "not created".to_string();
    }
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let turns = Database::open_read(home)
        .ok()
        .and_then(|db| {
            db.conn
                .query_row("SELECT COUNT(*) FROM turns", [], |row| row.get::<_, i64>(0))
                .ok()
        })
        .unwrap_or(0);
    format!("{} · {} turns", human_size(size), turns)
}

fn pretty_path(path: &Path) -> String {
    let home = home_dir();
    let text = path.to_string_lossy();
    let home = home.to_string_lossy();
    if let Some(rest) = text.strip_prefix(home.as_ref()) {
        format!("~{rest}")
    } else {
        text.to_string()
    }
}

fn antigravity_has_rows(path: &Path) -> bool {
    let Ok(conn) = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return false;
    };
    conn.query_row(
        "SELECT COUNT(*) FROM conversations_fts_content",
        [],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .unwrap_or(false)
}

fn print_harnesses(sources: &[Source]) {
    ui::section("Harnesses");
    let available = [
        ("claude", "Claude Code"),
        ("omp", "omp"),
        ("codex", "Codex"),
        ("opencode", "OpenCode"),
        ("gemini", "Gemini CLI"),
        ("pi", "pi"),
        ("antigravity", "Antigravity"),
    ];
    for (adapter, label) in available {
        let paths: Vec<&PathBuf> = sources
            .iter()
            .filter(|source| source.adapter.as_str() == adapter)
            .map(|source| &source.path)
            .collect();
        if paths.is_empty() {
            ui::item('–', label, "no sessions found");
            continue;
        }
        if adapter == "antigravity" && !paths.iter().any(|path| antigravity_has_rows(path)) {
            ui::item('–', label, "no conversations in local index");
            continue;
        }
        let noun = if adapter == "opencode" || adapter == "antigravity" {
            "database".to_string()
        } else if paths.len() == 1 {
            "1 transcript".to_string()
        } else {
            format!("{} transcripts", paths.len())
        };
        let root = if adapter == "opencode" || adapter == "antigravity" {
            paths[0].clone()
        } else {
            source_root(adapter, paths[0])
        };
        ui::item('✓', label, &format!("{noun:<18} {}", pretty_path(&root)));
    }
}

fn register_harnesses(command: &[String], dry_run: bool, verbose: bool) -> usize {
    ui::section(if dry_run {
        "MCP registration (dry run)"
    } else {
        "MCP registration"
    });
    let home = home_dir();
    let mut wrote = 0;

    if let Some(claude) = find_bin("claude", &[home.join(".local/bin/claude")]) {
        let add = vec![
            "mcp".to_string(),
            "add".to_string(),
            "--scope".to_string(),
            "user".to_string(),
            "agent-memory".to_string(),
            "--".to_string(),
        ];
        let remove = Some(vec![
            "mcp".to_string(),
            "remove".to_string(),
            "--scope".to_string(),
            "user".to_string(),
            "agent-memory".to_string(),
        ]);
        if register_cli(
            "Claude Code",
            &claude,
            &add,
            remove.as_deref(),
            command,
            dry_run,
            verbose,
        ) {
            wrote += 1;
        }
    } else {
        ui::item('–', "Claude Code", "CLI not found");
    }

    if let Some(codex) = find_bin("codex", &[home.join(".local/bin/codex")]) {
        let add = vec![
            "mcp".to_string(),
            "add".to_string(),
            "agent-memory".to_string(),
            "--".to_string(),
        ];
        let remove = Some(vec![
            "mcp".to_string(),
            "remove".to_string(),
            "agent-memory".to_string(),
        ]);
        if register_cli(
            "Codex",
            &codex,
            &add,
            remove.as_deref(),
            command,
            dry_run,
            verbose,
        ) {
            wrote += 1;
        }
    } else {
        ui::item('–', "Codex", "CLI not found");
    }

    if let Some(opencode) = find_bin("opencode", &[home.join(".opencode/bin/opencode")]) {
        let add = vec![
            "mcp".to_string(),
            "add".to_string(),
            "--global".to_string(),
            "agent-memory".to_string(),
            "--".to_string(),
        ];
        if register_cli("OpenCode", &opencode, &add, None, command, dry_run, verbose) {
            wrote += 1;
        }
    } else {
        ui::item('–', "OpenCode", "CLI not found");
    }

    let omp = home.join(".omp/agent/mcp.json");
    if omp.exists() || home.join(".omp").exists() {
        if dry_run {
            ui::item('→', "omp", "would register");
        } else {
            match add_to_json(&omp, &["mcpServers"], &command_entry(command)) {
                Ok(()) => {
                    ui::item('✓', "omp", "updated");
                    wrote += 1;
                    if verbose {
                        println!("      {}", omp.display());
                    }
                }
                Err(error) => ui::item('!', "omp", &format!("skipped: {error}")),
            }
        }
    } else {
        ui::item('–', "omp", "not detected");
    }

    let pi = home.join(".pi/agent/mcp.json");
    if pi.exists() || home.join(".pi").exists() {
        if dry_run {
            ui::item('→', "pi", "would register");
        } else {
            match add_to_json(&pi, &["mcpServers"], &command_entry(command)) {
                Ok(()) => {
                    ui::item('✓', "pi", "updated");
                    wrote += 1;
                    if verbose {
                        println!("      {}", pi.display());
                    }
                }
                Err(error) => ui::item('!', "pi", &format!("skipped: {error}")),
            }
        }
    } else {
        ui::item('–', "pi", "not detected");
    }

    let gemini = home.join(".gemini/settings.json");
    if gemini.exists() {
        if dry_run {
            ui::item('→', "Gemini CLI", "would register");
        } else {
            match add_to_json(&gemini, &["mcpServers"], &command_entry(command)) {
                Ok(()) => {
                    ui::item('✓', "Gemini CLI", "updated");
                    wrote += 1;
                    if verbose {
                        println!("      {}", gemini.display());
                    }
                }
                Err(error) => ui::item('!', "Gemini CLI", &format!("skipped: {error}")),
            }
        }
    } else {
        ui::item('–', "Gemini CLI", "not detected");
    }

    let antigravity = home.join(".gemini/config/mcp_config.json");
    if antigravity.exists() || home.join(".gemini/antigravity").exists() {
        if dry_run {
            ui::item('→', "Antigravity", "would register");
        } else {
            match add_to_json(&antigravity, &["mcpServers"], &command_entry(command)) {
                Ok(()) => {
                    ui::item('✓', "Antigravity", "updated");
                    wrote += 1;
                    if verbose {
                        println!("      {}", antigravity.display());
                    }
                }
                Err(error) => ui::item('!', "Antigravity", &format!("skipped: {error}")),
            }
        }
    } else {
        ui::item('–', "Antigravity", "not detected");
    }

    wrote
}

pub fn install(
    home: &Path,
    dry_run: bool,
    no_ingest: bool,
    verbose: bool,
    quiet: bool,
) -> Result<()> {
    if !dry_run {
        ensure_home(home)?;
    }
    let command = mcp_command(home);
    if !quiet {
        println!("agent-memory {}", env!("CARGO_PKG_VERSION"));
        println!("Data       {}", home.display());
        println!("Database   {}", database_summary(home));
    }
    let config = Config::load(home)?;
    let sources = discover(&config);
    print_harnesses(&sources);

    register_harnesses(&command, dry_run, verbose);

    if dry_run {
        println!("\nDry run: no files changed.");
        println!("Install with: agent-memory install");
        return Ok(());
    }

    if !no_ingest {
        ui::section("Importing sessions");
        let mut reporter = Reporter::new();
        let summary = ingest_with_progress(
            home,
            false,
            true,
            &[],
            Some(&mut |progress| {
                reporter.update(
                    progress.done,
                    progress.total,
                    progress.turns,
                    progress.redactions,
                )
            }),
        )?;
        reporter.finish(&summary_line(&summary));
        if summary.skipped_lock {
            println!("\nAnother import is already running. Try again in a moment.");
            return Ok(());
        }
    } else {
        println!("\nSkipped import (--no-ingest).");
    }

    if !quiet {
        println!("\nReady. Start a new harness session and ask:");
        println!("  \"Search my past sessions for …\"");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_json_config_is_initialized() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mcp_config.json");
        std::fs::write(&path, "").unwrap();
        add_to_json(&path, &["mcpServers"], &json!({"command": "agent-memory"})).unwrap();
        let value = read_json(&path).unwrap();
        assert_eq!(
            value["mcpServers"]["agent-memory"]["command"],
            "agent-memory"
        );
    }
}

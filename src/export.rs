use crate::db::Database;
use crate::util::{fmt_ms, truncate};
use anyhow::Result;
use rusqlite::params;
use std::fs;
use std::path::Path;

fn safe_name(sid: &str) -> String {
    let name: String = sid
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    if name.is_empty() {
        "session".to_string()
    } else {
        name
    }
}

pub fn export(home: &Path, out: Option<&Path>) -> Result<()> {
    let db = Database::open_read(home)?;
    let out = out
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join("digests"));
    fs::create_dir_all(&out)?;
    let mut stmt = db.conn.prepare(
        "SELECT key,sid,harness,cwd,title,started_at,ended_at,turns FROM sessions
         WHERE deleted=0 ORDER BY COALESCE(ended_at,started_at) DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<i64>>(5)?,
            row.get::<_, Option<i64>>(6)?,
            row.get::<_, i64>(7)?,
        ))
    })?;
    let mut count = 0usize;
    for row in rows {
        let (key, sid, harness, cwd, title, started, ended, turns) = row?;
        let dir = out.join(&harness);
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.md", safe_name(&sid)));
        let mut user_stmt = db.conn.prepare(
            "SELECT body FROM turns WHERE session_key=?1 AND role='user' AND body<>''
             ORDER BY seq LIMIT 20",
        )?;
        let users: Vec<String> = user_stmt
            .query_map([&key], |row| row.get::<_, String>(0))?
            .filter_map(Result::ok)
            .map(|body| truncate(&body.split_whitespace().collect::<Vec<_>>().join(" "), 400))
            .collect();
        let mut assistant_stmt = db.conn.prepare(
            "SELECT body FROM turns WHERE session_key=?1 AND role='assistant' AND body<>''
             ORDER BY seq DESC LIMIT 10",
        )?;
        let mut assists: Vec<String> = assistant_stmt
            .query_map([&key], |row| row.get::<_, String>(0))?
            .filter_map(Result::ok)
            .collect();
        assists.reverse();
        let mut lines = vec![
            format!("# {}", title.as_deref().unwrap_or(&sid)),
            String::new(),
            format!("- session: {sid}"),
            format!("- harness: {harness}"),
            format!("- cwd: {}", cwd.as_deref().unwrap_or("?")),
            format!("- date: {}", fmt_ms(started.or(ended))),
            format!("- turns: {turns}"),
            String::new(),
            "## User prompts".to_string(),
            String::new(),
        ];
        for body in users {
            lines.push(format!("- {}", body.replace('\n', " ")));
        }
        lines.push(String::new());
        lines.push("## Assistant highlights".to_string());
        lines.push(String::new());
        for body in assists {
            lines.push(format!(
                "- {}",
                truncate(&body.split_whitespace().collect::<Vec<_>>().join(" "), 400)
            ));
        }
        fs::write(&path, lines.join("\n") + "\n")?;
        count += 1;
    }
    let _ = params![];
    println!("wrote {count} digests to {}", out.display());
    println!("Index with qmd if installed:");
    println!(
        "  qmd collection add {} --name sessions --mask '**/*.md'",
        out.display()
    );
    println!("  qmd update && qmd embed");
    Ok(())
}

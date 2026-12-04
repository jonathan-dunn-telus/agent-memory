use crate::search::SearchHit;
use crate::ui::Style;
use crate::util::{fmt_count, fmt_relative, home_dir};
use std::time::Duration;

fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let prefix: String = text.chars().take(limit.saturating_sub(1)).collect();
    format!("{prefix}…")
}

fn short_cwd(cwd: Option<&str>) -> String {
    let Some(cwd) = cwd else {
        return "unknown".to_string();
    };
    let home = home_dir();
    let home = home.to_string_lossy();
    let mut text = cwd.to_string();
    if let Some(rest) = text.strip_prefix(home.as_ref()) {
        text = format!("~{rest}");
    }
    let parts: Vec<&str> = text.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    if text.chars().count() > 44 && parts.len() >= 2 {
        format!("…/{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        text
    }
}

fn role_label(role: &str, style: &Style) -> String {
    match role {
        "user" => style.green(role),
        "assistant" => style.cyan(role),
        "tool" => style.yellow(role),
        other => style.dim(other),
    }
}

fn highlight(snippet: &str, style: &Style) -> String {
    let mut out = String::new();
    let mut hot = String::new();
    let mut in_match = false;
    for ch in snippet.chars() {
        match ch {
            '»' => {
                if !hot.is_empty() {
                    out.push_str(&hot);
                    hot.clear();
                }
                in_match = true;
            }
            '«' => {
                if !hot.is_empty() {
                    out.push_str(&style.match_text(&hot));
                    hot.clear();
                }
                in_match = false;
            }
            _ if in_match => hot.push(ch),
            _ => out.push(ch),
        }
    }
    if !hot.is_empty() {
        out.push_str(&hot);
    }
    out
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn plural(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        singular.to_string()
    } else {
        plural.to_string()
    }
}

pub fn search(
    hits: &[SearchHit],
    query: &str,
    harness: Option<&str>,
    elapsed: Duration,
    style: &Style,
) -> String {
    let mut grouped: Vec<(&str, Vec<&SearchHit>)> = Vec::new();
    for hit in hits {
        if let Some((_, group)) = grouped.iter_mut().find(|(sid, _)| *sid == hit.sid) {
            group.push(hit);
        } else {
            grouped.push((&hit.sid, vec![hit]));
        }
    }

    let scope = harness.unwrap_or("all harnesses");
    let mut out = vec![
        format!(
            "  {} {}  {}",
            style.accent("◆"),
            style.bold("agent-memory"),
            style.dim("search")
        ),
        format!(
            "    {}  {}  {}  {}  {}",
            style.bold(&format!("\"{query}\"")),
            style.dim("·"),
            style.dim(scope),
            style.dim("·"),
            style.dim(&format!(
                "{} {}  ·  {} ms",
                grouped.len(),
                plural(grouped.len(), "session", "sessions"),
                elapsed.as_millis().max(1)
            ))
        ),
        String::new(),
    ];

    if grouped.is_empty() {
        out.push("  No sessions matched.".to_string());
        out.push(String::new());
        out.push(format!(
            "  {}",
            style.dim(
                "Try fewer terms, a different harness, or `agent-memory sessions --since 30d`."
            )
        ));
        return out.join("\n");
    }

    for (index, (sid, group)) in grouped.iter().enumerate() {
        let first = group[0];
        out.push(format!(
            "  {:>2}  {}",
            style.bold(&(index + 1).to_string()),
            style.cyan(sid)
        ));
        out.push(format!(
            "      {}  {}  {}  {}  {}",
            style.dim(&short_cwd(first.cwd.as_deref())),
            style.dim("·"),
            style.dim(&fmt_relative(first.at)),
            style.dim("·"),
            style.dim(&format!("{} turns", fmt_count(first.turns)))
        ));
        if let Some(title) = &first.title {
            out.push(format!(
                "      {}",
                style.bold(&clip(&one_line(title), 100))
            ));
        }
        for hit in group {
            let snippet = hit.snippet.as_deref().unwrap_or("");
            let snippet = clip(&one_line(snippet), 150);
            out.push(format!(
                "      {} {} {}  {}",
                style.dim("›"),
                role_label(&hit.role, style),
                style.dim(&format!("#{}", hit.seq)),
                highlight(&snippet, style)
            ));
        }
        let start = (first.seq - 2).max(1);
        let end = start + 14;
        out.push(format!(
            "      {} {}",
            style.dim("→"),
            style.dim(&format!(
                "agent-memory read {sid} --from {start} --to {end}"
            ))
        ));
        out.push(String::new());
    }
    out.pop();
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(sid: &str, title: &str) -> SearchHit {
        SearchHit {
            sid: sid.to_string(),
            harness: "omp".to_string(),
            cwd: Some("/Users/test/work/project".to_string()),
            title: Some(title.to_string()),
            seq: 10,
            role: "assistant".to_string(),
            at: Some(1_767_261_600_000),
            snippet: Some("… started the »TypeSafe« »gateway« change…".to_string()),
            score: -1.0,
            turns: 1200,
        }
    }

    #[test]
    fn plain_render_has_no_ansi_and_keeps_read_hint() {
        let out = search(
            &[hit("omp:abc", "Typesafe gateway")],
            "typesafe gateway",
            Some("omp"),
            Duration::from_millis(14),
            &Style::plain(),
        );
        assert!(!out.contains('\x1b'));
        assert!(out.contains("omp:abc"));
        assert!(out.contains("agent-memory read omp:abc"));
        assert!(out.contains("TypeSafe"));
        assert!(out.contains("1 session"));
    }

    #[test]
    fn no_hits_has_a_next_step() {
        let out = search(
            &[],
            "nothing",
            None,
            Duration::from_millis(3),
            &Style::plain(),
        );
        assert!(out.contains("No sessions matched"));
        assert!(out.contains("Try fewer terms"));
    }
}

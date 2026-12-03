use regex::Regex;
use std::sync::LazyLock;

struct Rule {
    re: Regex,
    replacement: &'static str,
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    [
        (
            r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----",
            "[REDACTED PRIVATE KEY]",
        ),
        (
            r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*",
            "[REDACTED PRIVATE KEY]",
        ),
        (r"\bsk-proj-[A-Za-z0-9_-]{12,}", "[REDACTED_KEY]"),
        (r"\bsk-[A-Za-z0-9_-]{12,}", "[REDACTED_KEY]"),
        (
            r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{12,}",
            "[REDACTED_TOKEN]",
        ),
        (
            r"\bgithub_pat_[A-Za-z0-9_]{20,}",
            "[REDACTED_TOKEN]",
        ),
        (r"\bxox[baprs]-[A-Za-z0-9-]{10,}", "[REDACTED_TOKEN]"),
        (r"\bAKIA[0-9A-Z]{16}\b", "[REDACTED_KEY]"),
        (r"\bAIza[0-9A-Za-z_-]{30,}", "[REDACTED_KEY]"),
        (r"\bglpat-[A-Za-z0-9_-]{15,}", "[REDACTED_TOKEN]"),
        (r"\bnpm_[A-Za-z0-9]{20,}", "[REDACTED_TOKEN]"),
        (r"\bhf_[A-Za-z0-9]{20,}", "[REDACTED_TOKEN]"),
        (
            r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
            "[REDACTED_JWT]",
        ),
        (
            r"(?i)(authorization\s*:\s*(?:bearer|basic)\s+)([A-Za-z0-9._~+/=-]{12,})",
            "$1[REDACTED]",
        ),
        (
            r#"(?i)\b(api[_-]?key|access[_-]?token|refresh[_-]?token|client[_-]?secret|password|passwd)\b(\s*[:=]\s*)(["'])([^"']{6,})(["'])"#,
            "$1$2$3[REDACTED]$5",
        ),
        (
            r"(?i)([?&](?:token|key|secret|signature|sig|password)=)([^&\s]{8,})",
            "$1[REDACTED]",
        ),
    ]
    .into_iter()
    .map(|(pattern, replacement)| Rule {
        re: Regex::new(pattern).unwrap(),
        replacement,
    })
    .collect()
});

static ENV_ASSIGN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)\b([A-Z][A-Z0-9_]*)(\s*=\s*)([^\s#]+)").unwrap());

fn is_secret_key(key: &str) -> bool {
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"]
        .iter()
        .any(|needle| key.contains(needle))
}

fn env_replacement(caps: &regex::Captures<'_>) -> Option<String> {
    let key = caps.get(1)?.as_str();
    let value = caps.get(3)?.as_str();
    if !is_secret_key(key) || value.chars().count() < 6 {
        return None;
    }
    if !value.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    Some(format!("{}{}[REDACTED]", &caps[1], &caps[2]))
}

fn apply_env(text: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut count = 0;
    for caps in ENV_ASSIGN.captures_iter(text) {
        let Some(m) = caps.get(0) else { continue };
        let Some(replacement) = env_replacement(&caps) else {
            continue;
        };
        out.push_str(&text[last..m.start()]);
        out.push_str(&replacement);
        last = m.end();
        count += 1;
    }
    out.push_str(&text[last..]);
    (out, count)
}

pub fn redact_text(text: &str) -> (String, usize) {
    if text.is_empty() {
        return (String::new(), 0);
    }
    let mut out = text.to_string();
    let mut count = 0;
    for rule in RULES.iter() {
        let matches = rule.re.find_iter(&out).count();
        if matches > 0 {
            out = rule.re.replace_all(&out, rule.replacement).into_owned();
            count += matches;
        }
    }
    let (next, env_count) = apply_env(&out);
    out = next;
    count += env_count;
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_redacted(input: &str, marker: &str) {
        let (out, _) = redact_text(input);
        assert!(out.contains(marker), "missing {marker}: {out}");
        assert!(!out.contains("abcdefghijklmnop"), "leaked: {out}");
    }

    #[test]
    fn redacts_keys_and_tokens() {
        assert_redacted("OPENAI_API_KEY=sk-proj-abcdefghijklmnop", "[REDACTED]");
        assert_redacted("token ghp_abcdefghijklmnop", "[REDACTED_TOKEN]");
        assert_redacted("Authorization: Bearer abcdefghijklmnop", "[REDACTED]");
        assert_redacted("PASSWORD=hunter2", "[REDACTED]");
        assert_redacted("password: \"hunter2\"", "[REDACTED]");
        assert_redacted(
            "-----BEGIN OPENSSH PRIVATE KEY-----\nabc",
            "[REDACTED PRIVATE KEY]",
        );
    }

    #[test]
    fn preserves_normal_code() {
        for input in [
            "let token = get_token();",
            "MAX_TOKENS=4096",
            "normal code token = getToken()",
            "the key insight is simple",
        ] {
            let (out, count) = redact_text(input);
            assert_eq!(out, input);
            assert_eq!(count, 0);
        }
    }
}

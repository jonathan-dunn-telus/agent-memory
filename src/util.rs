use anyhow::{Context, Result};
use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_home() -> PathBuf {
    std::env::var_os("AGENT_MEMORY_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".agent-memory"))
}

pub fn db_path(home: &Path) -> PathBuf {
    home.join("memory.sqlite")
}

pub fn now_s() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn sha1_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hash_str(value: &str) -> String {
    sha1_hex(value.as_bytes())
}

pub fn ensure_home(home: &Path) -> Result<()> {
    fs::create_dir_all(home).with_context(|| format!("create {}", home.display()))?;
    chmod_private(home, 0o700);
    Ok(())
}

pub fn chmod_private(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(mode);
            let _ = fs::set_permissions(path, perms);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

pub fn secure_db_files(home: &Path) {
    let base = db_path(home);
    for suffix in ["", "-wal", "-shm"] {
        let mut path = base.clone().into_os_string();
        path.push(suffix);
        let path = PathBuf::from(path);
        if path.exists() {
            chmod_private(&path, 0o600);
        }
    }
}

static SINCE_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)^(\d+)\s*([hdwmy])$").unwrap());

pub fn parse_since(value: Option<&str>) -> Option<i64> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    if let Some(caps) = SINCE_RE.captures(value) {
        let n: i64 = caps.get(1)?.as_str().parse().ok()?;
        let unit = match caps.get(2)?.as_str().to_ascii_lowercase().as_str() {
            "h" => 3600,
            "d" => 86400,
            "w" => 604800,
            "m" => 2592000,
            "y" => 31536000,
            _ => return None,
        };
        return Some((Utc::now().timestamp() - n * unit) * 1000);
    }
    to_ms_str(value)
}

pub fn to_ms(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => {
            let v = n.as_f64()?;
            if v <= 0.0 {
                None
            } else if v > 1e12 {
                Some(v as i64)
            } else {
                Some((v * 1000.0) as i64)
            }
        }
        Value::String(s) => to_ms_str(s),
        _ => None,
    }
}

pub fn to_ms_str(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(value) {
        return Some(dt.timestamp_millis());
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d"] {
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(value, fmt) {
            return Some(Utc.from_utc_datetime(&dt).timestamp_millis());
        }
        if let Ok(date) = chrono::NaiveDate::parse_from_str(value, fmt) {
            let dt = date.and_hms_opt(0, 0, 0)?;
            return Some(Utc.from_utc_datetime(&dt).timestamp_millis());
        }
    }
    // Trim fractional seconds that chrono's rfc3339 parser may reject.
    if let Some(stripped) = value.split('.').next() {
        if let Ok(dt) = DateTime::parse_from_rfc3339(&format!("{stripped}Z")) {
            return Some(dt.timestamp_millis());
        }
    }
    None
}

pub fn fmt_relative(ms: Option<i64>) -> String {
    let Some(ms) = ms else {
        return "unknown".to_string();
    };
    let now = Utc::now().timestamp_millis();
    let diff = now.saturating_sub(ms);
    if diff < 60_000 {
        "just now".to_string()
    } else if diff < 3_600_000 {
        format!("{}m ago", diff / 60_000)
    } else if diff < 86_400_000 {
        format!("{}h ago", diff / 3_600_000)
    } else if diff < 30 * 86_400_000 {
        format!("{}d ago", diff / 86_400_000)
    } else {
        fmt_ms(Some(ms))
    }
}

pub fn fmt_count(value: i64) -> String {
    let raw = value.to_string();
    let mut out = String::new();
    for (index, ch) in raw.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn fmt_ms(ms: Option<i64>) -> String {
    let Some(ms) = ms else {
        return "?".to_string();
    };
    match Utc.timestamp_millis_opt(ms).single() {
        Some(dt) => dt.format("%Y-%m-%d %H:%M").to_string(),
        None => "?".to_string(),
    }
}

static ANSI_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\x1b(?:[@-Z\\-_]|\[[0-?]*[ -/]*[@-~])").unwrap());
static CTRL_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]").unwrap());
static BLANK_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\n{4,}").unwrap());
static BASE64_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"[A-Za-z0-9+/]{4096,}={0,2}").unwrap());
static NOISE_RES: LazyLock<Vec<regex::Regex>> = LazyLock::new(|| {
    [
        r"(?is)<system-reminder>.*?</system-reminder>",
        r"(?is)<environment_context>.*?</environment_context>",
        r"(?is)<permissions instructions>.*?</permissions instructions>",
        r"(?is)<user_instructions>.*?</user_instructions>",
    ]
    .iter()
    .map(|p| regex::Regex::new(p).unwrap())
    .collect()
});

pub fn clean_text(value: &str) -> String {
    let mut out = value.replace("\r\n", "\n").replace('\r', "\n");
    out = ANSI_RE.replace_all(&out, "").into_owned();
    out = CTRL_RE.replace_all(&out, "").into_owned();
    for re in NOISE_RES.iter() {
        out = re.replace_all(&out, "").into_owned();
    }
    out = BASE64_RE.replace_all(&out, "[binary omitted]").into_owned();
    out = BLANK_RE.replace_all(&out, "\n\n\n").into_owned();
    out.trim().to_string()
}

pub fn truncate(text: &str, limit: usize) -> String {
    if limit == 0 || text.chars().count() <= limit {
        return text.to_string();
    }
    let prefix: String = text.chars().take(limit).collect();
    format!(
        "{prefix}\n… [truncated {} chars]",
        text.chars().count() - limit
    )
}

pub fn one_line_title(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(120).collect()
}

/// Quote a command for display. This is for humans, not shell execution.
pub fn shell_quote(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_string();
    }
    if arg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_./:@+=,".contains(c))
    {
        return arg.to_string();
    }
    format!("'{}'", arg.replace('\'', "'\\''"))
}

pub fn quote_command(parts: &[String]) -> String {
    parts
        .iter()
        .map(|p| shell_quote(p))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn read_json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_json_atomic(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if path.exists() {
        let stamp = Utc::now().format("%Y%m%d%H%M%S");
        let backup = path.with_file_name(format!(
            "{}.bak-agent-memory-{}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            stamp
        ));
        fs::copy(path, backup)?;
    }
    let tmp = path.with_file_name(format!(
        "{}.tmp-agent-memory",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    let mut file = fs::File::create(&tmp)?;
    writeln!(file, "{}", serde_json::to_string_pretty(value)?)?;
    file.sync_all()?;
    chmod_private(&tmp, 0o600);
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Find a command in PATH without an extra dependency.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = fs::metadata(&candidate) {
                    if meta.permissions().mode() & 0o111 != 0 {
                        return Some(candidate);
                    }
                }
            }
            #[cfg(not(unix))]
            {
                return Some(candidate);
            }
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                let candidate = dir.join(format!("{name}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

pub struct IngestLock {
    path: PathBuf,
    pidfile: PathBuf,
}

impl IngestLock {
    pub fn new(home: &Path) -> Self {
        let path = home.join(".ingest.lock");
        let pidfile = path.join("pid");
        Self { path, pidfile }
    }

    pub fn acquire(&self) -> bool {
        for _ in 0..2 {
            match fs::create_dir(&self.path) {
                Ok(()) => {
                    let _ = fs::write(&self.pidfile, std::process::id().to_string());
                    return true;
                }
                Err(_) => {
                    if self.is_stale() {
                        let _ = fs::remove_file(&self.pidfile);
                        let _ = fs::remove_dir(&self.path);
                        continue;
                    }
                    return false;
                }
            }
        }
        false
    }

    fn is_stale(&self) -> bool {
        let pid = fs::read_to_string(&self.pidfile)
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok());
        #[cfg(unix)]
        if let Some(pid) = pid {
            // SAFETY: signal 0 performs only an existence/permission check and
            // does not deliver a signal. A stale or recycled PID can produce a
            // false "alive" result; the age fallback still recovers the lock.
            let alive = unsafe { libc::kill(pid as i32, 0) == 0 };
            if !alive {
                return true;
            }
        }
        let age = fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .unwrap_or(Duration::ZERO);
        age > Duration::from_secs(3600)
    }
}

impl Drop for IngestLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.pidfile);
        let _ = fs::remove_dir(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_round_trip() {
        assert_eq!(to_ms_str("2026-01-01T10:00:00Z"), Some(1767261600000));
        assert_eq!(to_ms_str("2026-01-01"), Some(1767225600000));
        assert_eq!(fmt_ms(Some(1767261600000)), "2026-01-01 10:00");
    }

    #[test]
    fn seconds_are_converted_to_ms() {
        assert_eq!(to_ms(&serde_json::json!(1767261600)), Some(1767261600000));
        assert_eq!(
            to_ms(&serde_json::json!(1767261600000i64)),
            Some(1767261600000)
        );
    }

    #[test]
    fn clean_strips_noise_and_ansi() {
        let raw = "a\x1b[31mred\x1b[0m<system-reminder>x</system-reminder> b";
        assert_eq!(clean_text(raw), "ared b");
    }

    #[test]
    fn truncates_on_char_boundary() {
        let out = truncate("ééééé", 2);
        assert!(out.starts_with("éé"));
        assert!(out.contains("truncated 3 chars"));
    }

    #[test]
    fn since_units() {
        let now = Utc::now().timestamp();
        let v = parse_since(Some("1d")).unwrap() / 1000;
        assert!((v - (now - 86400)).abs() < 3);
    }
}

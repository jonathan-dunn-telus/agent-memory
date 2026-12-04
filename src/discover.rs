use crate::adapters::Adapter;
use crate::config::Config;
use crate::util::home_dir;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct Source {
    pub adapter: Adapter,
    pub path: PathBuf,
}

fn expand(value: &str) -> PathBuf {
    if let Some(rest) = value.strip_prefix("~/") {
        home_dir().join(rest)
    } else {
        PathBuf::from(value)
    }
}

fn first_existing(candidates: Vec<Option<PathBuf>>) -> Option<PathBuf> {
    candidates.into_iter().flatten().find(|path| path.exists())
}

fn jsonl_files(root: &Path) -> Vec<PathBuf> {
    WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.into_path())
        .filter(|path| path.extension().and_then(|s| s.to_str()) == Some("jsonl"))
        .collect()
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

pub fn discover(config: &Config) -> Vec<Source> {
    let home = home_dir();
    let mut sources = Vec::new();

    if config.enabled("claude") {
        let root = first_existing(vec![
            config.path("claude").map(expand),
            env_path("CLAUDE_CONFIG_DIR"),
            Some(home.join(".claude")),
        ]);
        if let Some(root) = root {
            for path in jsonl_files(&root.join("projects")) {
                sources.push(Source {
                    adapter: Adapter::Claude,
                    path,
                });
            }
        }
    }

    if config.enabled("omp") {
        let root = first_existing(vec![
            config.path("omp").map(expand),
            env_path("OMP_HOME"),
            Some(home.join(".omp")),
        ]);
        if let Some(root) = root {
            let mut roots = vec![root.clone()];
            let profiles = root.join("profiles");
            if profiles.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&profiles) {
                    for entry in entries.flatten() {
                        if entry.path().is_dir() {
                            roots.push(entry.path());
                        }
                    }
                }
            }
            for current in roots {
                for path in jsonl_files(&current.join("agent").join("sessions")) {
                    sources.push(Source {
                        adapter: Adapter::Omp,
                        path,
                    });
                }
            }
        }
    }

    if config.enabled("pi") {
        let root = first_existing(vec![
            config.path("pi").map(expand),
            env_path("PI_HOME"),
            Some(home.join(".pi")),
        ]);
        if let Some(root) = root {
            let mut roots = vec![root.clone()];
            let profiles = root.join("profiles");
            if profiles.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&profiles) {
                    for entry in entries.flatten() {
                        if entry.path().is_dir() {
                            roots.push(entry.path());
                        }
                    }
                }
            }
            for current in roots {
                for path in jsonl_files(&current.join("agent").join("sessions")) {
                    sources.push(Source {
                        adapter: Adapter::Pi,
                        path,
                    });
                }
            }
        }
    }

    if config.enabled("codex") {
        let root = first_existing(vec![
            config.path("codex").map(expand),
            env_path("CODEX_HOME"),
            Some(home.join(".codex")),
        ]);
        if let Some(root) = root {
            for sub in ["sessions", "archived_sessions"] {
                for path in jsonl_files(&root.join(sub)) {
                    sources.push(Source {
                        adapter: Adapter::Codex,
                        path,
                    });
                }
            }
        }
    }

    if config.enabled("opencode") {
        let mut candidates = vec![
            config.path("opencode").map(expand),
            env_path("OPENCODE_DATA"),
            env_path("XDG_DATA_HOME").map(|p| p.join("opencode").join("opencode.db")),
            Some(home.join(".local/share/opencode/opencode.db")),
            Some(home.join(".config/opencode/opencode.db")),
        ];
        if cfg!(windows) {
            if let Some(appdata) = env_path("APPDATA") {
                candidates.push(Some(appdata.join("opencode").join("opencode.db")));
            }
        }
        if let Some(path) = first_existing(candidates).filter(|p| p.is_file()) {
            sources.push(Source {
                adapter: Adapter::OpenCode,
                path,
            });
        }
    }

    if config.enabled("gemini") {
        let root = first_existing(vec![
            config.path("gemini").map(expand),
            env_path("GEMINI_HOME"),
            Some(home.join(".gemini")),
        ]);
        if let Some(root) = root {
            let chats = root.join("tmp");
            for entry in WalkDir::new(chats)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_file())
            {
                let path = entry.into_path();
                if path.extension().and_then(|s| s.to_str()) == Some("json")
                    && path
                        .parent()
                        .and_then(|p| p.file_name())
                        .and_then(|s| s.to_str())
                        == Some("chats")
                {
                    sources.push(Source {
                        adapter: Adapter::Gemini,
                        path,
                    });
                }
            }
        }
    }

    if config.enabled("antigravity") {
        let mut candidates = vec![
            config.path("antigravity").map(expand),
            env_path("ANTIGRAVITY_HOME"),
            Some(home.join(".gemini/antigravity")),
            Some(home.join(".antigravity")),
        ];
        if cfg!(windows) {
            if let Some(appdata) = env_path("APPDATA") {
                candidates.push(Some(appdata.join("Antigravity")));
            }
        }
        if let Some(root) = first_existing(candidates) {
            let db = if root.is_dir() {
                root.join("conversation_summaries.db")
            } else {
                root
            };
            if db.is_file() {
                sources.push(Source {
                    adapter: Adapter::Antigravity,
                    path: db,
                });
            }
        }
    }

    for extra in &config.extra_sources {
        let Some(adapter) = extra.name.parse::<Adapter>().ok() else {
            eprintln!("warning: unknown extra source adapter: {}", extra.name);
            continue;
        };
        let path = expand(&extra.path);
        if path.is_dir() {
            for file in jsonl_files(&path) {
                sources.push(Source {
                    adapter,
                    path: file,
                });
            }
        } else if path.exists() {
            sources.push(Source { adapter, path });
        }
    }

    let mut seen = HashSet::new();
    sources.retain(|source| {
        let path = source.path.canonicalize().unwrap_or(source.path.clone());
        seen.insert((source.adapter, path))
    });
    sources.sort_by(|a, b| {
        a.adapter
            .as_str()
            .cmp(b.adapter.as_str())
            .then_with(|| a.path.cmp(&b.path))
    });
    sources
}
